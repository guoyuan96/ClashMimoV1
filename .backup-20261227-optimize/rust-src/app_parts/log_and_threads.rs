// ---- 日志：内存封顶 500、落盘 core.log、5MB 轮转 ----
fn log_level_of(line: &str) -> String {
    let lower = line.to_lowercase();
    for lv in ["debug", "info", "error", "warning", "warn"] {
        if lower.contains(&format!("level={}", lv)) || lower.contains(&format!("[{}]", lv)) {
            return if lv == "warn" { "warning".into() } else { lv.into() };
        }
    }
    "info".into()
}
// P0-007：日志大小上限。用“先拷贝到 .1 再截断”而不是 rename：
// root 内核以 `>> core.log`（O_APPEND）常驻写同一个 fd，rename 后它仍写旧 inode（.1 继续涨、新 core.log 收不到日志）；
// 截断保留 inode，所有写入者下一次 O_APPEND 写自动从新文件末尾继续。
fn rotate_log_copy_truncate(path: &Path, max_bytes: u64) -> bool {
    let len = match std::fs::metadata(path) { Ok(m) => m.len(), Err(_) => return false };
    if len <= max_bytes { return false; }
    let mut backup = path.as_os_str().to_os_string();
    backup.push(".1");
    let backup = PathBuf::from(backup);
    if std::fs::copy(path, &backup).is_err() { return true; } // 备份失败也不要让日志无限涨：下面照常截断
    match std::fs::OpenOptions::new().write(true).open(path) {
        Ok(f) => f.set_len(0).is_ok(),
        Err(_) => false,
    }
}
// 错误单独追加写入 logs/error.log（只追加、永不覆盖/清空），用户直接看这个文件排查。
// 同一条错误 60 秒内只写一次：轮询类失败每 3 秒重试，不刷爆文件也不闪界面。
fn append_error_log(shared: &SharedState, line: &str) {
    {
        let mut sh = lock_bg(shared);
        let now = now_ms();
        if sh.last_error_log_key == line && now - sh.last_error_log_at < 60_000 { return; }
        sh.last_error_log_key = line.to_string();
        sh.last_error_log_at = now;
    }
    let f = error_log_file();
    if let Some(d) = f.parent() { let _ = std::fs::create_dir_all(d); }
    rotate_log_copy_truncate(&f, 5 * 1024 * 1024);
    if let Ok(mut fh) = std::fs::OpenOptions::new().create(true).append(true).open(&f) {
        let _ = writeln!(fh, "{} [error] {}", chrono::Utc::now().to_rfc3339(), line);
    }
}
// ---- 后台线程纪律（P0-005）：统一命名创建、失败可感知、panic 记录并监督重启 ----
fn spawn_named<F>(name: &str, f: F) -> Result<std::thread::JoinHandle<()>, String>
where F: FnOnce() + Send + 'static {
    std::thread::Builder::new().name(name.to_string()).spawn(f)
        .map_err(|e| format!("创建后台线程 {} 失败：{}", name, e))
}
fn spawn_named_value<T, F>(name: &str, f: F) -> Result<std::thread::JoinHandle<T>, String>
where T: Send + 'static, F: FnOnce() -> T + Send + 'static {
    std::thread::Builder::new().name(name.to_string()).spawn(f)
        .map_err(|e| format!("创建后台线程 {} 失败：{}", name, e))
}
/// 后台路径取锁：线程 panic 造成锁中毒时继续使用内部数据（state 是整份 Value，不会停在半写对象）；
/// 业务通道 dispatch 仍 fail-closed，不经过这里。
static LOCK_POISON_LOGGED: AtomicBool = AtomicBool::new(false);
fn lock_bg(shared: &SharedState) -> std::sync::MutexGuard<'_, Shared> {
    // 统一中毒策略：后台/分支路径继续使用内部整份 JSON 状态（不会停在半写对象），只记一次 error.log；
    // dispatch 入口与 state 查询仍 fail-closed（map_err），恢复由 panic 钩子/监督器重启完成。
    lock_bg_with(shared, || {
        append_error_log_direct(&format!("[{}] [error] 状态锁曾被 panic 中毒：已恢复使用内部状态继续运行，请检查 logs/panic.log 与状态一致性", chrono::Utc::now().to_rfc3339()));
    })
}
/// 锁中毒恢复核心（on_first_poison 只在进程内第一次遇到中毒时调用，便于测试注入/不碰真实日志文件）。
fn lock_bg_with<F: FnOnce()>(shared: &SharedState, on_first_poison: F) -> std::sync::MutexGuard<'_, Shared> {
    match shared.lock() {
        Ok(g) => g,
        Err(poisoned) => {
            if !LOCK_POISON_LOGGED.swap(true, Ordering::SeqCst) { on_first_poison(); }
            poisoned.into_inner()
        }
    }
}
fn panic_payload_text(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() { (*s).to_string() }
    else if let Some(s) = payload.downcast_ref::<String>() { s.clone() }
    else { "(非字符串 panic 载荷)".into() }
}
/// 常驻后台循环监督：线程 panic/意外返回后写 error.log 并按 2/4/8/16 秒退避重启，退出中不再重启。
fn spawn_supervised(shared: &SharedState, name: &'static str, body: fn(SharedState)) {
    fn report(shared: &SharedState, line: &str) { push_log(shared, line); }
    spawn_supervised_with(shared, name, body, 2, report);
}
/// 可测版本：backoff_base=2 时退避为 2/4/8/16 秒；测试传 0（不睡眠）并注入日志回调，避免写真实日志目录。
fn spawn_supervised_with(
    shared: &SharedState,
    name: &'static str,
    body: fn(SharedState),
    backoff_base: u64,
    report: fn(&SharedState, &str),
) {
    let s = shared.clone();
    let started = spawn_named(name, move || {
        let mut failures: u32 = 0;
        loop {
            let s_run = s.clone();
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || body(s_run)));
            if lock_bg(&s).quitting { return; }
            let detail = match outcome {
                Ok(()) => "循环意外返回".to_string(),
                Err(p) => format!("panic：{}", panic_payload_text(p.as_ref())),
            };
            failures = failures.saturating_add(1);
            let backoff = backoff_base.saturating_pow(failures.min(4));
            report(&s, &format!("level=error 后台线程 {} 异常（{}），{} 秒后自动重启（第 {} 次）", name, detail, backoff, failures));
            let started_at = Instant::now();
            while started_at.elapsed() < Duration::from_secs(backoff) {
                std::thread::sleep(Duration::from_millis(200));
                if lock_bg(&s).quitting { return; }
            }
        }
    });
    if let Err(e) = started {
        report(shared, &format!("level=error 常驻后台线程 {} 无法启动：{}", name, e));
    }
}
/// P0-008：panic 诊断落盘（panic.log 1MB 轮转 + error.log [PANIC] 行 5MB 截断式轮转）。
/// 抽成接收 logs 目录的纯函数，便于单元测试用临时目录验证而不碰真实数据目录。
/// 只做文件 append，不取 Shared 锁（panic 可能就发生在持锁代码里，取锁会死锁）。
fn write_panic_diagnostics(logs: &Path, stamp: &str, thread: &str, loc: &str, msg: &str) {
    let _ = std::fs::create_dir_all(logs);
    let panic_log = logs.join("panic.log");
    if std::fs::metadata(&panic_log).map(|m| m.len()).unwrap_or(0) > 1024 * 1024 {
        let _ = std::fs::rename(&panic_log, logs.join("panic.log.1"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&panic_log) {
        let _ = writeln!(f, "{} thread={} location={} panic={}", stamp, thread, loc, msg);
    }
    let err_log = logs.join("error.log");
    rotate_log_copy_truncate(&err_log, 5 * 1024 * 1024);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&err_log) {
        let _ = writeln!(f, "{} [error] [PANIC] thread={} location={} {}", stamp, thread, loc, msg);
    }
}
/// P0-008：panic 钩子只做异步信号/锁安全的最小动作（直接追加文件，不取 Shared 锁），
/// 避免 panic 发生在持锁代码里时在钩子里再次死锁。
fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let msg = panic_payload_text(info.payload()).replace('\n', " | ");
        let thread = std::thread::current().name().map(|s| s.to_string()).unwrap_or_else(|| "<未命名线程>".into());
        let loc = info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column())).unwrap_or_default();
        write_panic_diagnostics(&data_dir().join("logs"), &chrono::Utc::now().to_rfc3339(), &thread, &loc, &msg);
        default(info);
    }));
}
fn push_log(shared: &SharedState, line: &str) {
    let level = log_level_of(line);
    if level == "error" { append_error_log(shared, line); }
    let entry = json!({"t": local_now().format("%H:%M:%S").to_string(), "line": line, "level": level});
    let quitting = {
        let mut sh = lock_bg(shared);
        sh.logs.push(entry);
        if sh.logs.len() > 500 { sh.logs.remove(0); }
        sh.log_write_count += 1;
        let rotate = sh.log_write_count % 500 == 0;
        if rotate {
            // 截断式轮转（保留 inode）：root 内核常驻持有 core.log 的 O_APPEND fd，rename 会让它继续写 .1 且新日志丢失
            rotate_log_copy_truncate(&core_log_file(), 5 * 1024 * 1024);
        }
        sh.quitting
    };
    let f = core_log_file();
    if let Some(d) = f.parent() { let _ = std::fs::create_dir_all(d); }
    if let Ok(mut fh) = std::fs::OpenOptions::new().create(true).append(true).open(&f) {
        let _ = writeln!(fh, "{} {}", chrono::Utc::now().to_rfc3339(), line);
    }
    if quitting { return; }
    // P0-007：前端日志页只通过 state 轮询读取（src 内没有任何 window.api.on('log') 订阅），
    // 逐行 app.emit("log") 只会把每条日志反复序列化并跨 webview 发送，debug 级别下会放大 CPU/内存占用，已移除。
    maybe_alert_callback(shared, line, &level);
    maybe_switch_on_timeout(shared, line, &level);
}
fn maybe_alert_callback(shared: &SharedState, line: &str, level: &str) {
    if !["error", "warning"].contains(&level) { return; }
    let dest = match line.split("-->").nth(1) { Some(d) => d.trim(), None => return };
    let dest = dest.split_whitespace().next().unwrap_or("");
    let (host, port) = match dest.rsplit_once(':') { Some((h, p)) => (h.trim_matches(|c| c == '[' || c == ']').to_lowercase(), p.parse::<u16>().unwrap_or(0)), None => return };
    if !["localhost", "127.0.0.1", "::1"].contains(&host.as_str()) { return; }
    let lower = line.to_lowercase();
    if !["fail", "error", "refused", "timeout", "deadline", "reset", "unreachable", "拒绝", "失败", "超时"].iter().any(|k| lower.contains(k)) { return; }
    let (app, skip) = {
        let mut sh = lock_bg(shared);
        let state_port = sh.state.get("port").and_then(|v| v.as_u64()).unwrap_or(MIXED_PORT as u64) as u16;
        if [state_port, CONTROL_PORT, DNS_PORT].contains(&port) { return; }
        if now_ms() - sh.last_callback_alert_at < 5 * 60 * 1000 { return; }
        sh.last_callback_alert_at = now_ms();
        (sh.app.clone(), sh.quitting)
    };
    if skip { return; }
    if let Some(app) = app {
        let _ = app.emit("callback-alert", json!(format!("桌面 App 登录回调可能失败\n\n{}\n\n回调已直连不走代理；若仍失败，多半是桌面 App 没在监听回调端口，重新打开该 App 再登录一次。", line)));
    }
}

