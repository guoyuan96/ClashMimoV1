/// P0-005：dispatch 工作线程 panic 时拦住并转成通道错误；若 panic 前状态已被改动，按调用前快照恢复。
/// 写盘路径可传入（单测用临时路径），生产传 state_file()。
fn catch_dispatch_panic<F>(shared: &SharedState, channel: &str, state_before_call: Option<&Value>, path: &Path, f: F) -> Result<Value, String>
where F: FnOnce() -> Result<Value, String> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(r) => r,
        Err(p) => {
            let msg = format!("通道 {} 内部线程异常（panic）：{}", channel, panic_payload_text(p.as_ref()));
            if let Some(prev) = state_before_call {
                if let Err(e) = restore_state_at(path, shared, prev) {
                    push_log(shared, &format!("level=error panic 后回滚状态失败（{}）：{}", msg, e));
                }
            }
            Err(msg)
        }
    }
}
// P1-001: write-request idempotency. Same requestId arriving again (frontend timeout retry or
// double click) is not executed twice: while in-flight returns "still processing"; after completion
// replays the same result (Ok or Err) inside the TTL window, never writes state twice.
const WRITE_REQ_TTL_MS: i64 = 5 * 60 * 1000;
const WRITE_REQ_MAX: usize = 64;
struct WriteRequestCache {
    inflight: std::collections::HashSet<String>,
    done: std::collections::VecDeque<(String, i64, Result<Value, String>)>,
}
impl WriteRequestCache {
    fn new() -> Self {
        Self { inflight: std::collections::HashSet::new(), done: std::collections::VecDeque::new() }
    }
}
static WRITE_REQUEST_CACHE: Mutex<Option<WriteRequestCache>> = Mutex::new(None);
enum WriteRequestClaim { New, Replay(Result<Value, String>), InFlight }
fn validate_request_id(rid: &str) -> Result<(), String> {
    let ok = !rid.is_empty() && rid.len() <= 128
        && rid.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'));
    if ok { Ok(()) } else { Err("请求标识 requestId 格式不对（仅允许字母数字和 - _ . :，最长 128）".into()) }
}
fn claim_write_request(rid: &str) -> WriteRequestClaim {
    let mut guard = WRITE_REQUEST_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let cache = guard.get_or_insert_with(WriteRequestCache::new);
    let now = now_ms();
    while let Some((_, at, _)) = cache.done.front() {
        if now - *at > WRITE_REQ_TTL_MS || cache.done.len() >= WRITE_REQ_MAX { cache.done.pop_front(); } else { break; }
    }
    if let Some((_, _, result)) = cache.done.iter().find(|(k, _, _)| k == rid) {
        return WriteRequestClaim::Replay(result.clone());
    }
    if cache.inflight.contains(rid) { return WriteRequestClaim::InFlight; }
    cache.inflight.insert(rid.to_string());
    WriteRequestClaim::New
}
fn finish_write_request(rid: &str, result: Result<Value, String>) {
    let mut guard = WRITE_REQUEST_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let cache = guard.get_or_insert_with(WriteRequestCache::new);
    cache.inflight.remove(rid);
    cache.done.push_back((rid.to_string(), now_ms(), result));
    while cache.done.len() > WRITE_REQ_MAX { cache.done.pop_front(); }
}
/// P1-001: idempotent wrapper for write channels. Read channels or missing requestId run once.
/// The closure itself is expected to run inside catch_dispatch_panic; still catches here so the
/// in-flight entry is always released even if f panics.
fn execute_write_request<F>(channel: &str, request_id: Option<&str>, f: F) -> Result<Value, String>
where F: FnOnce() -> Result<Value, String> {
    let Some(rid) = request_id.map(str::trim).filter(|s| !s.is_empty()) else { return f(); };
    if let Err(e) = validate_request_id(rid) { return Err(e); }
    match claim_write_request(rid) {
        WriteRequestClaim::Replay(r) => return r,
        WriteRequestClaim::InFlight => return Err(format!("请求 {} 仍在处理中（{}），请等待完成后刷新状态核对，不要重复提交", rid, channel)),
        WriteRequestClaim::New => {}
    }
    let result = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(r) => r,
        Err(p) => Err(format!("通道 {} 内部线程异常（panic）：{}", channel, panic_payload_text(p.as_ref()))),
    };
    finish_write_request(rid, result.clone());
    result
}
#[tauri::command]
async fn bridge(window: tauri::WebviewWindow, channel: String, arg: Value, request_id: Option<String>, state: State<'_, SharedState>) -> Result<Value, String> {
    // 安全项 5：热更新分级授权。window 由 Tauri 按调用方窗口注入（前端不传、伪造不了），
    // 以窗口当前 URL 的 origin 判来源：打包界面全通道；热更新界面（http://127.0.0.1:47638，
    // 已签名验签）与认不出的来源只许只读/低风险白名单，敏感通道在此拒绝、不进 dispatch。
    // URL 读不到按 Unknown 处理（fail-closed，只给白名单）。
    let tier = match window.url() {
        Ok(u) => crate::ipc::caller_tier(u.scheme(), u.host_str(), u.port()),
        Err(_) => crate::ipc::CallerTier::Unknown,
    };
    if let Err(e) = crate::ipc::authorize_channel(tier, &channel) {
        if channel != "client-error" {
            push_log(state.inner(), &format!("level=error [FORBIDDEN] 通道 {} 被分级授权拒绝：{}", channel, e));
        }
        return Err(e);
    }
    let shared = state.inner().clone();
    let ch = channel.clone();
    let shared_err = shared.clone();
    let state_before_call = shared.lock().ok().map(|sh| sh.state.clone());
    let rollback_path = state_file();
    let mutating = is_mutating_channel(&channel);
    let result = tauri::async_runtime::spawn_blocking(move || {
        let run_once = || catch_dispatch_panic(&shared, &channel, state_before_call.as_ref(), &rollback_path, || dispatch(&shared, &channel, &arg));
        if mutating {
            execute_write_request(&channel, request_id.as_deref(), run_once)
        } else {
            run_once()
        }
    }).await;
    let result = match result {
        Ok(r) => r,
        Err(e) => Err(format!("通道 {} 执行任务未能完成（{}）", ch, e)),
    };
    if let Err(e) = &result {
        // 后端通道失败写 error.log（同错 60 秒去重）；系统代理打开已不再有冲突确认流程
        if ch != "client-error" {
            push_log(&shared_err, &format!("level=error [{}] 通道 {} 失败：{}", crate::ipc::classify_error(e).as_str(), ch, e));
        }
    }
    result
}

// ---- 单实例锁（std 等价实现，不新增依赖；离线 Cargo 缓存里没有 tauri-plugin-single-instance）----
// 第一个实例绑住 127.0.0.1:47639 当锁并监听聚焦请求；第二个实例绑不上就发握手请求已有实例
// 显示并聚焦主窗口，然后自己退出，绝不建第二个窗口/内核去抢 47617/19092 等端口。
// 若 47639 被无关软件占着（握手对不上），不拒绝启动：写 error.log 后无锁继续，避免误杀。
// 握手带随机 nonce（2026-12-23 扫描修复）：本机任意进程占 47639 回复固定 "ClashMimoV1 ok" 曾能让第二次启动
// 误判已有实例而静默退出；现在请求带随机 16 位 hex，响应必须原样回显该 nonce 才算已有实例
const SINGLE_TAG: &str = "ClashMimoGPTV1";
fn single_nonce() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut out = String::new();
    for i in 0..2u8 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(((now_ms() as u128) << 32) ^ ((std::process::id() as u128) << 8) ^ (i as u128));
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}
fn focus_nonce(line: &str) -> Option<&str> {
    let mut it = line.split_whitespace();
    if it.next() != Some(SINGLE_TAG) || it.next() != Some("focus") { return None; }
    let n = it.next()?;
    if it.next().is_some() || !(16..=64).contains(&n.len()) || !n.chars().all(|c| c.is_ascii_hexdigit()) { return None; }
    Some(n)
}
#[allow(dead_code)]
fn is_focus_request(line: &str) -> bool { focus_nonce(line).is_some() }
fn is_focus_response(line: &str, nonce: &str) -> bool { line.trim() == format!("{} ok {}", SINGLE_TAG, nonce) }
fn append_error_log_direct(line: &str) {
    let f = error_log_file();
    if let Some(d) = f.parent() { let _ = std::fs::create_dir_all(d); }
    rotate_log_copy_truncate(&f, 5 * 1024 * 1024);
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&f) {
        let _ = writeln!(file, "{}", line);
    }
}
// 返回 Some(listener)=本实例是主实例；None=端口被无关软件占、无锁继续；已有 V2 在跑时直接退出进程
fn single_instance_gate() -> Option<std::net::TcpListener> {
    match std::net::TcpListener::bind(("127.0.0.1", SINGLE_PORT)) {
        Ok(l) => Some(l),
        Err(e) => {
            let addr: std::net::SocketAddr = format!("127.0.0.1:{}", SINGLE_PORT).parse().unwrap();
            let handshake_ok = (|| -> bool {
                let mut stream = match std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(800)) {
                    Ok(s) => s, Err(_) => return false,
                };
                let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
                let _ = stream.set_write_timeout(Some(Duration::from_millis(800)));
                let nonce = single_nonce();
                if stream.write_all(format!("{} focus {}\n", SINGLE_TAG, nonce).as_bytes()).is_err() { return false; }
                let mut buf = String::new();
                let _ = BufReader::new(&stream).read_line(&mut buf);
                is_focus_response(&buf, &nonce)
            })();
            if handshake_ok {
                append_error_log_direct("level=warning VueClashMimoV1 已在运行，第二次启动已请求聚焦已有窗口并退出（单实例锁）");
                std::process::exit(0);
            }
            append_error_log_direct(&format!(
                "level=error 单实例端口 127.0.0.1:{} 被其他软件占用（{}）且握手对不上，本次无单实例锁继续启动", SINGLE_PORT, e));
            None
        }
    }
}
fn focus_main_window(shared: &SharedState) {
    let app = { shared.lock_ui().app.clone() };
    match app {
        Some(app) => {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
        }
        None => { shared.lock_ui().pending_focus = true; }
    }
}
fn start_single_instance_listener(listener: std::net::TcpListener, shared: SharedState) {
    let shared_err = shared.clone();
    if let Err(e) = spawn_named("single-instance-listener", move || {
        for conn in listener.incoming() {
            let mut stream = match conn { Ok(s) => s, Err(_) => continue };
            let _ = stream.set_read_timeout(Some(Duration::from_millis(1000)));
            let mut line = String::new();
            let _ = BufReader::new(&stream).read_line(&mut line);
            if let Some(nonce) = focus_nonce(&line) {
                let _ = stream.write_all(format!("{} ok {}\n", SINGLE_TAG, nonce).as_bytes());
                push_log(&shared, "第二次启动已聚焦已有窗口（单实例锁），未新建窗口/内核");
                focus_main_window(&shared);
            }
        }
    }) {
        // 监听线程起不来：仍占着 47639 但没人应答，后续第二次启动仍不会误退（握手失败会无锁继续），只是无法自动聚焦
        push_log(&shared_err, &format!("level=error 单实例聚焦监听线程创建失败（{}）：再次启动不会自动聚焦已有窗口", e));
    }
}

