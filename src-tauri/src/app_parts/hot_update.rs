// ---- 界面热更新（不用打包）----
// Tauri 包内界面是编译时嵌进去的，改 App.vue 原本必须重新打包。热更新做法与 V1 一致：
// Rust 起一个只绑 127.0.0.1:47638 的静态服务器托管数据目录的 renderer-dist，
// 窗口导航到 http://127.0.0.1:47638/ 加载界面；2 秒轮询 index.html 内容哈希，
// 同步了新构建就自动刷新。改界面只需同步 renderer-dist 到
// ~/Library/Application Support/VueClashMimoV1/renderer-dist/，不用打包、不用重启。
// 绝不读 ~/Desktop：桌面是 macOS TCC 保护目录，未签名/adhoc 签名每次打包
// 身份都变，每次启动读桌面都会弹「访问桌面文件夹」权限框（2026-12-22 用户反馈）。
// 数据目录不在 TCC 保护范围，启动不弹框。热更新目录不存在/服务器起不来时
// 退回包内界面，不影响使用。IPC 权限由
// capabilities/default.json 的 remote urls 放行这个本地 origin 调 bridge，
// bridge 入口按 origin 分级授权（安全项 5，见 ipc.rs
// REMOTE_ALLOWED_CHANNELS）：只许只读/低风险白名单，剪贴板/订阅原文/TUN/
// 设置写入/内核控制等敏感通道只许打包界面。热更新界面因此是只读查看；
// 要做敏感操作，删数据目录 renderer-dist 后重启回打包界面。
// 签名校验（2026-12-27 安全项）：renderer-dist 必须带 Ed25519 签名的
// hot-manifest.json/hot-manifest.sig（公钥内置 security.rs，私钥只在
// 开发者本机，scripts/sign-hot-update.mjs 签名）。启动、轮询变化、
// 每个文件请求都验签+逐文件哈希；签名不对/文件被换一律拒绝提供并
// 回打包界面，签好同步过来后轮询自动恢复热更新，不用重启。
fn hot_dist_dir() -> PathBuf {
    if let Ok(d) = std::env::var("VUECLASHMIMO_GPTV1_RENDERER") { if !d.is_empty() { return PathBuf::from(d); } }
    data_dir().join("renderer-dist")
}
fn hot_sig(index: &Path) -> String {
    // 按内容哈希判变化，不看 mtime：同步工具 touch/重写相同内容不触发整页重载（首页闪烁根源之一）
    match std::fs::read(index) {
        Ok(bytes) => {
            let mut hash: u64 = 0xcbf29ce484222325;
            for b in &bytes { hash ^= *b as u64; hash = hash.wrapping_mul(0x100000001b3); }
            format!("{}:{:016x}", bytes.len(), hash)
        }
        Err(_) => String::new(),
    }
}
fn hot_mime(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        _ => "application/octet-stream",
    }
}
// 把请求路径解析到 dist 目录内：解 %XX、拒绝 .. 穿越，目录落到 index.html
fn hot_resolve(dist: &Path, raw_path: &str) -> Option<PathBuf> {
    let path = raw_path.split(['?', '#']).next().unwrap_or("/");
    let bytes = path.as_bytes();
    let mut decoded: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
            decoded.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else { decoded.push(bytes[i]); i += 1; }
    }
    let decoded = String::from_utf8(decoded).ok()?;
    let mut out = dist.to_path_buf();
    for part in decoded.split('/') {
        if part.is_empty() || part == "." { continue; }
        if part == ".." || part.contains('\\') { return None; }
        out.push(part);
    }
    // 根路径/目录路径一律落到 index.html：不能只靠 out.is_dir() 判断，
    // 目录不存在或刚被替换时 is_dir 为 false，会把目录本身当文件去读导致 404
    if out.is_dir() || decoded.ends_with('/') { out.push("index.html"); }
    Some(out)
}
// 热更新服务器连接上限 + 读行长度上限（2026-12-23 扫描修复）：旧版每连接无限起线程、read_line 不设上限，
// 本机恶意进程可开大量连接或发无换行超长行耗内存/线程栈；现限制并发 16、单行/头各 2KB、写超时 5 秒
static HOT_CONNS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
struct HotConnGuard;
impl Drop for HotConnGuard { fn drop(&mut self) { HOT_CONNS.fetch_sub(1, Ordering::SeqCst); } }
fn read_line_limited<R: BufRead>(r: &mut R, max: usize) -> Option<String> {
    let mut buf: Vec<u8> = Vec::new();
    loop {
        let avail = match r.fill_buf() { Ok(b) => b, Err(_) => return None };
        if avail.is_empty() { if buf.is_empty() { return None; } break; }
        if let Some(pos) = avail.iter().position(|&b| b == b'\n') {
            if buf.len() + pos + 1 > max { return None; }
            buf.extend_from_slice(&avail[..=pos]);
            r.consume(pos + 1);
            break;
        }
        if buf.len() + avail.len() > max { return None; }
        let n = avail.len();
        buf.extend_from_slice(avail);
        r.consume(n);
    }
    Some(String::from_utf8_lossy(&buf).into_owned())
}
fn serve_hot_conn(mut stream: std::net::TcpStream, dist: &Path) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let mut reader = BufReader::new(match stream.try_clone() { Ok(s) => s, Err(_) => return });
    let line = match read_line_limited(&mut reader, 2048) { Some(l) => l, None => return };
    let mut host_ok = false;
    let mut header_bytes = 0usize;
    loop {
        let h = match read_line_limited(&mut reader, 2048) { Some(h) => h, None => return };
        let t = h.trim();
        if t.is_empty() { break; }
        header_bytes += h.len();
        if header_bytes > 8192 { return; }
        if t.to_lowercase().starts_with("host:") {
            let v = t[5..].trim();
            host_ok = v == format!("127.0.0.1:{}", HOT_PORT) || v == format!("localhost:{}", HOT_PORT);
        }
    }
    let parts: Vec<&str> = line.split_whitespace().collect();
    let (method, raw_path) = if parts.len() >= 2 { (parts[0], parts[1]) } else { ("", "/") };
    let reply = |stream: &mut std::net::TcpStream, code: &str, mime: &str, body: &[u8]| {
        let head = format!("HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
            code, mime, body.len());
        let _ = stream.write_all(head.as_bytes());
        if method != "HEAD" { let _ = stream.write_all(body); }
        let _ = stream.flush();
    };
    if !host_ok { reply(&mut stream, "403 Forbidden", "text/plain", b"forbidden"); return; }
    if method != "GET" && method != "HEAD" { reply(&mut stream, "405 Method Not Allowed", "text/plain", b"method"); return; }
    // 逐请求验签：启动后文件被换/清单被改，立刻拒绝提供（不靠启动时那一次）
    let manifest = match crate::security::verify_hot_dist(dist) {
        Ok(m) => m,
        Err(_) => { reply(&mut stream, "403 Forbidden", "text/plain", b"hot update signature invalid"); return; }
    };
    // 词法检查之后再做真实路径校验：dist 目录内的符号链接若指向目录外（如 state.json），
    // canonicalize 后不在 root 下，一律拒绝；单文件上限 64MB，防超大文件整读进内存
    match hot_resolve(dist, raw_path).and_then(|f| {
        let root = std::fs::canonicalize(dist).ok()?;
        let target = std::fs::canonicalize(&f).ok()?;
        if !target.starts_with(&root) { return None; }
        let meta = std::fs::metadata(&target).ok()?;
        if !meta.is_file() || meta.len() > 64 * 1024 * 1024 { return None; }
        let body = std::fs::read(&target).ok()?;
        // 只提供签名清单内的文件且哈希一致（清单/签名文件本身不提供）
        let rel = target.strip_prefix(&root).ok()?
            .to_string_lossy().replace('\\', "/");
        if !manifest.allows(&rel, &body) { return None; }
        Some((target, body))
    }) {
        Some((f, body)) => reply(&mut stream, "200 OK", hot_mime(&f), &body),
        None => reply(&mut stream, "404 Not Found", "text/plain", b"not found"),
    }
}
/// 打包界面地址（签名不对时回这里）：macOS/Linux tauri://localhost，
/// Windows https://tauri.localhost（与 ipc.rs origin 判定一致）。
fn bundled_ui_url() -> &'static str {
    #[cfg(target_os = "windows")]
    { "https://tauri.localhost/" }
    #[cfg(not(target_os = "windows"))]
    { "tauri://localhost/" }
}
fn navigate_bundled(app: &AppHandle) -> bool {
    if let Some(w) = app.get_webview_window("main") {
        if let Ok(u) = tauri::Url::parse(bundled_ui_url()) {
            return w.navigate(u).is_ok();
        }
    }
    false
}
fn start_hot_update(shared: &SharedState, app: &AppHandle) {
    let dist = hot_dist_dir();
    let index = dist.join("index.html");
    if !index.is_file() {
        push_log(shared, &format!("界面热更新：数据目录 {} 不存在，使用包内界面（同步 renderer-dist 到数据目录后重启即热更新，不读桌面、不弹桌面权限）", index.display()));
        return;
    }
    let listener = match std::net::TcpListener::bind(("127.0.0.1", HOT_PORT)) {
        Ok(l) => l,
        Err(e) => {
            push_log(shared, &format!("level=error 界面热更新服务器 127.0.0.1:{} 启动失败（{}），使用包内界面", HOT_PORT, e));
            return;
        }
    };
    let dist_srv = dist.clone();
    if let Err(e) = spawn_named("hot-server", move || {
        for conn in listener.incoming() {
            if let Ok(stream) = conn {
                let cur = HOT_CONNS.fetch_add(1, Ordering::SeqCst);
                if cur >= 16 { HOT_CONNS.fetch_sub(1, Ordering::SeqCst); drop(stream); continue; }
                let d = dist_srv.clone();
                let g = HotConnGuard;
                let _ = std::thread::Builder::new().name("hot-conn".into()).stack_size(128 * 1024).spawn(move || {
                    let _g = g;
                    serve_hot_conn(stream, &d);
                });
            }
        }
    }) {
        // 服务器线程没起来时不能导航到 127.0.0.1:47638（会白屏），直接用包内界面
        push_log(shared, &format!("level=error 界面热更新服务线程创建失败（{}），使用包内界面", e));
        return;
    }
    // 先验签再导航：签名不对不加载热更新界面，停在打包界面；
    // 服务器与轮询照常起，签好同步过来后自动切过去（不用重启）
    let mut hot_active = false;
    match crate::security::verify_hot_dist(&dist) {
        Ok(_) => {
            let url = format!("http://127.0.0.1:{}/index.html", HOT_PORT);
            if let Some(w) = app.get_webview_window("main") {
                if let Ok(u) = tauri::Url::parse(&url) {
                    match w.navigate(u) {
                        Ok(()) => {
                            hot_active = true;
                            push_log(shared, &format!("界面热更新：签名校验通过，已加载数据目录 {}（改界面构建签名后同步 renderer-dist 到数据目录自动刷新，不用打包；热更新界面只读，敏感操作请用打包界面）", dist.display()));
                        }
                        Err(e) => push_log(shared, &format!("level=error 界面热更新导航失败：{}，使用包内界面", e)),
                    }
                }
            }
        }
        Err(e) => push_log(shared, &format!("level=error {}，使用包内界面（构建后运行 node scripts/sign-hot-update.mjs renderer-dist 签名再同步）", e)),
    }
    // 轮询 index.html+清单+签名变化（同步工具整文件替换，fs watch 易丢事件，
    // 2 秒轮询兜底，同 V1）。变化后先验签：通过才刷热更新；不通过回打包
    // 界面并记错误（同一份坏签名只记一次）；之后签好同步过来自动恢复。
    let shared_watch = shared.clone();
    let app_watch = app.clone();
    let shared_hot_err = shared.clone();
    let watch_dist = dist.clone();
    if let Err(e) = spawn_named("hot-watch", move || {
        let sig_of = |d: &Path| format!("{}|{}|{}",
            hot_sig(&d.join("index.html")),
            hot_sig(&d.join(crate::security::HOT_MANIFEST_NAME)),
            hot_sig(&d.join(crate::security::HOT_SIGNATURE_NAME)));
        let mut sig = sig_of(&watch_dist);
        let mut active = hot_active;
        loop {
            std::thread::sleep(Duration::from_secs(2));
            if shared_watch.lock_runtime().quitting { return; }
            let cur = sig_of(&watch_dist);
            if cur == sig { continue; }
            std::thread::sleep(Duration::from_millis(600)); // 等 assets/清单同步完再判，避免刷到一半
            let cur2 = sig_of(&watch_dist);
            if cur2 == sig { continue; }
            sig = cur2;
            match crate::security::verify_hot_dist(&watch_dist) {
                Ok(_) => {
                    if let Some(w) = app_watch.get_webview_window("main") {
                        let u = format!("http://127.0.0.1:{}/index.html?hot={}", HOT_PORT, now_ms());
                        if let Ok(parsed) = tauri::Url::parse(&u) {
                            if w.navigate(parsed).is_ok() {
                                active = true;
                                push_log(&shared_watch, "界面热更新：签名校验通过，自动刷新界面（不用打包）");
                            }
                        }
                    }
                }
                Err(e) => {
                    if active && navigate_bundled(&app_watch) {
                        push_log(&shared_watch, &format!("level=error {}，已回包内界面", e));
                    } else if !active {
                        push_log(&shared_watch, &format!("level=error {}，继续使用包内界面", e));
                    }
                    active = false;
                }
            }
        }
    }) {
        push_log(&shared_hot_err, &format!("level=warning 界面热更新轮询线程创建失败（{}），本次运行不会自动刷新界面", e));
    }
}

