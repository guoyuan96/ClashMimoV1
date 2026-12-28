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
// 进程内日志写锁：轮转与整行写入必须串行。旧写法 writeln!(fh, "{} [error] {}", ts, line) 会拆成多次
// write 系统调用，多线程并发时两条日志交错拼成一行（真机 error.log 2026-12-27 02:42 出现
// `ts ts [error] [error] ...` 乱码实证）。现在都先拼好整行，再在锁内一次 write_all（O_APPEND）。
// 锁序：只允许「先放 Shared 锁、再取 LOG_WRITE_LOCK」，持 LOG_WRITE_LOCK 时绝不再取 Shared 锁。
static LOG_WRITE_LOCK: Mutex<()> = Mutex::new(());
const LOG_MAX_BYTES: u64 = 5 * 1024 * 1024;
/// 不加锁的整行单次写入（panic 钩子专用：panic 可能就发生在持 LOG_WRITE_LOCK 的线程，取锁会死锁）。
fn append_log_line_raw(path: &Path, line: &str) {
    if let Some(d) = path.parent() { let _ = std::fs::create_dir_all(d); }
    let mut buf = String::with_capacity(line.len() + 1);
    buf.push_str(line);
    if !buf.ends_with('\n') { buf.push('\n'); }
    if let Ok(mut fh) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = fh.write_all(buf.as_bytes());
    }
}
/// 轮转检查 + 整行单次写入（所有应用侧写 core.log / error.log 的统一入口）。
fn append_log_line(path: &Path, line: &str) {
    let _g = LOG_WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    rotate_log_copy_truncate(path, LOG_MAX_BYTES);
    append_log_line_raw(path, line);
}
fn rotate_log_safe(path: &Path, max_bytes: u64) -> bool {
    let _g = LOG_WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    rotate_log_copy_truncate(path, max_bytes)
}
// 错误单独追加写入 logs/error.log（只追加、永不覆盖/清空），用户直接看这个文件排查。
// 同一条错误 60 秒内只写一次：轮询类失败每 3 秒重试，不刷爆文件也不闪界面。
fn append_error_log(shared: &SharedState, line: &str) {
    {
        let mut sh = lock_bg(shared);
        let now = now_ms();
        if sh.ui.last_error_log_key == line && now - sh.ui.last_error_log_at < 60_000 { return; }
        sh.ui.last_error_log_key = line.to_string();
        sh.ui.last_error_log_at = now;
    }
    append_log_line(&error_log_file(), &format!("{} [error] {}", chrono::Utc::now().to_rfc3339(), line));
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
fn lock_bg(shared: &SharedState) -> SharedGuard<'_> {
    // 统一中毒策略：后台/分支路径继续使用内部整份 JSON 状态（不会停在半写对象），只记一次 error.log；
    // dispatch 入口与 state 查询仍 fail-closed（map_err），恢复由 panic 钩子/监督器重启完成。
    lock_bg_with(shared, || {
        append_error_log_direct(&format!("[{}] [error] 状态锁曾被 panic 中毒：已恢复使用内部状态继续运行，请检查 logs/panic.log 与状态一致性", chrono::Utc::now().to_rfc3339()));
    })
}
/// 锁中毒恢复核心（on_first_poison 只在进程内第一次遇到中毒时调用，便于测试注入/不碰真实日志文件）。
fn lock_bg_with<F: FnOnce()>(shared: &SharedState, on_first_poison: F) -> SharedGuard<'_> {
    let (guard, poisoned) = shared.lock_recover();
    if poisoned && !LOCK_POISON_LOGGED.swap(true, Ordering::SeqCst) { on_first_poison(); }
    guard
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
            if s.lock_runtime().quitting { return; }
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
                if s.lock_runtime().quitting { return; }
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
    // 不取 LOG_WRITE_LOCK：panic 可能发生在持该锁的线程（取锁会死锁）；整行单次 write_all 减小交错窗口
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&panic_log) {
        let _ = f.write_all(format!("{} thread={} location={} panic={}\n", stamp, thread, loc, msg).as_bytes());
    }
    let err_log = logs.join("error.log");
    rotate_log_copy_truncate(&err_log, LOG_MAX_BYTES);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&err_log) {
        let _ = f.write_all(format!("{} [error] [PANIC] thread={} location={} {}\n", stamp, thread, loc, msg).as_bytes());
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
    let quitting = {
        let mut sh = lock_bg(shared);
        sh.ui.log_seq += 1;
        let entry = json!({"seq": sh.ui.log_seq, "t": local_now().format("%H:%M:%S").to_string(), "line": line, "level": level});
        sh.ui.logs.push(entry.clone());
        if sh.ui.logs.len() > 500 { sh.ui.logs.remove(0); }
        sh.ui.log_pending.push(entry);
        if sh.ui.log_pending.len() > 200 { sh.ui.log_pending.drain(..100); }
        sh.ui.log_write_count += 1;
        sh.runtime.quitting
    };
    // 整行单次写入 + 锁内轮转（原先在 Shared 锁内每 500 行轮转一次，轮转截断与并发写可能撕裂某一行）
    append_log_line(&core_log_file(), &format!("{} {}", chrono::Utc::now().to_rfc3339(), line));
    if quitting { return; }
    // P2 日志实时推送：批量合并推送（不是逐行 emit）——error/warning 立即推，
    // 其余最多 500ms 一批；前端按 seq 去重增量追加，logs 轮询保留作兜底校准。
    // 只推应用日志（push_log）；内核 stdout 直写 core.log 的行仍靠轮询读文件。
    {
        let now = now_ms();
        let batch = {
            let mut sh = lock_bg(shared);
            if level == "error" || level == "warning" || now - sh.ui.log_last_emit_ms >= 500 {
                sh.ui.log_last_emit_ms = now;
                std::mem::take(&mut sh.ui.log_pending)
            } else { Vec::new() }
        };
        if !batch.is_empty() {
            if let Some(app) = shared.lock_ui().app.clone() {
                let _ = app.emit("log-batch", json!(batch));
            }
        }
    }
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
        if now_ms() - sh.ui.last_callback_alert_at < 5 * 60 * 1000 { return; }
        sh.ui.last_callback_alert_at = now_ms();
        (sh.ui.app.clone(), sh.runtime.quitting)
    };
    if skip { return; }
    if let Some(app) = app {
        let _ = app.emit("callback-alert", json!(format!("桌面 App 登录回调可能失败\n\n{}\n\n回调已直连不走代理；若仍失败，多半是桌面 App 没在监听回调端口，重新打开该 App 再登录一次。", line)));
    }
}

/// 订阅自动更新循环（P1）：每 60 秒检查一次，间隔读 state.subAutoUpdateHours
/// （默认 24h，0=关，设置页可改、改完下轮生效）。到期订阅走与手动刷新完全相同
/// 的 dispatch("refresh-sub") 通道（https/SSRF 校验、下载互斥、事务热重载都复用，
/// 不另开后门）；失败记日志且 1 小时内不重试同一条。日志只记订阅名，不记 URL/token。
fn sub_auto_update_loop(shared: SharedState) {
    let mut last_attempt: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
    loop {
        // 分段睡眠，退出时及时停，不拖住 cleanup
        for _ in 0..60 {
            if shared.lock_runtime().quitting { return; }
            std::thread::sleep(Duration::from_secs(1));
        }
        let (hours, due) = {
            let sh = lock_bg(&shared);
            let hours = sh.state.get("subAutoUpdateHours").and_then(|v| v.as_u64()).unwrap_or(24);
            let now = now_ms();
            let due: Vec<(String, String)> = subs(&sh.state).iter().filter_map(|s| {
                let id = s.get("id").and_then(|v| v.as_str())?.to_string();
                let updated_at = s.get("updatedAt").and_then(|v| v.as_i64()).unwrap_or(0);
                let last = last_attempt.get(&id).copied().unwrap_or(0);
                if sub_auto_due(updated_at, hours, now, last) {
                    Some((id, s.get("name").and_then(|v| v.as_str()).unwrap_or("订阅").to_string()))
                } else { None }
            }).collect();
            (hours, due)
        };
        if hours == 0 { continue; }
        for (id, name) in due {
            if shared.lock_runtime().quitting { return; }
            last_attempt.insert(id.clone(), now_ms());
            match dispatch(&shared, "refresh-sub", &json!(id)) {
                Ok(_) => push_log(&shared, &format!("订阅「{}」已自动更新（间隔 {} 小时）", name, hours)),
                Err(e) => push_log(&shared, &format!("level=warning 订阅「{}」自动更新失败，1 小时后重试：{}", name, e)),
            }
        }
    }
}
