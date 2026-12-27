// ---- 系统代理（macOS networksetup / Linux gsettings）----
fn mac_services() -> Vec<String> {
    let (_, out) = run_cmd("networksetup", &["-listallnetworkservices"]);
    out.lines().skip(1).map(|s| s.trim().to_string()).filter(|s| !s.is_empty() && !s.starts_with('*')).collect()
}
fn parse_proxy_out(out: &str) -> Value {
    let get = |k: &str| out.lines().find_map(|l| l.strip_prefix(&format!("{}:", k))).map(|v| v.trim().to_string()).unwrap_or_default();
    json!({"enabled": get("Enabled").eq_ignore_ascii_case("yes"), "host": get("Server"),
      "port": get("Port").parse::<u64>().unwrap_or(0)})
}
// 系统代理读写互斥锁：写入(networksetup×N)与回读/缓存刷新不能交错。
// 否则界面每 3 秒 state 轮询或看门狗可能在写一半时读到“没开”，把这个半成品缓存 5 秒，
// 随后的回读判失败并误报“打开系统代理失败”（真机点测 2026-12-23 00:45 复现）。
static PROXY_OP_LOCK: Mutex<()> = Mutex::new(());
// 切换系统的代理端口/开关期间置位，看门狗看到就跳过本轮，避免把“正在写”误判成“被外部关闭”。
struct ProxyBusyGuard(SharedState);
impl Drop for ProxyBusyGuard {
    fn drop(&mut self) { let mut sh=lock_bg(&self.0); sh.runtime.proxy_busy=sh.runtime.proxy_busy.saturating_sub(1); }
}
fn proxy_busy_guard(shared: &SharedState) -> ProxyBusyGuard {
    shared.lock_runtime().proxy_busy += 1;
    ProxyBusyGuard(shared.clone())
}
// 只读单个网络服务的 Web/HTTPS/SOCKS 三个系统代理项（2026-12-25 规范：范围统一为主用服务/租约服务）。
fn service_proxy_state_raw(svc: &str) -> Value {
    #[cfg(target_os = "macos")]
    {
        // 三协议并行读：串行 3 次 networksetup 是开关关闭慢的主因之一
        let ((w_ok, w), (sec_ok, sec), (socks_ok, socks)) = std::thread::scope(|sc| {
            let a = sc.spawn(|| run_cmd("networksetup", &["-getwebproxy", svc]));
            let b = sc.spawn(|| run_cmd("networksetup", &["-getsecurewebproxy", svc]));
            let c = sc.spawn(|| run_cmd("networksetup", &["-getsocksfirewallproxy", svc]));
            (a.join().unwrap_or((false, String::new())), b.join().unwrap_or((false, String::new())), c.join().unwrap_or((false, String::new())))
        });
        let known = w_ok && sec_ok && socks_ok;
        json!({"service": svc, "active": known, "queryKnown": known,
            "web": if w_ok { parse_proxy_out(&w) } else { Value::Null },
            "secure": if sec_ok { parse_proxy_out(&sec) } else { Value::Null },
            "socks": if socks_ok { parse_proxy_out(&socks) } else { Value::Null }})
    }
    #[cfg(target_os = "linux")]
    {
        let (mode_ok, mode) = run_cmd("gsettings", &["get", "org.gnome.system.proxy", "mode"]);
        let (host_ok, host) = run_cmd("gsettings", &["get", "org.gnome.system.proxy.http", "host"]);
        let (port_ok, port) = run_cmd("gsettings", &["get", "org.gnome.system.proxy.http", "port"]);
        let known = mode_ok && host_ok && port_ok;
        let port: u64 = port.trim().parse().unwrap_or(0);
        if !known { return json!({"service":svc,"active":false,"queryKnown":false,"web":null,"secure":null,"socks":null}); }
        if mode.contains("manual") && port > 0 {
            let h = host.trim().trim_matches('\'');
            json!({"service": svc, "active": true, "web": {"enabled": true, "host": h, "port": port},
                "secure": {"enabled": false, "host": "", "port": 0}, "socks": {"enabled": false, "host": "", "port": 0}})
        } else {
            json!({"service": svc, "active": true, "web": {"enabled": false, "host": "", "port": 0},
                "secure": {"enabled": false, "host": "", "port": 0}, "socks": {"enabled": false, "host": "", "port": 0}})
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        Value::Null
    }
}
// 强制重读当前主用服务（默认路由实时探测，不用 5 秒缓存）；识别失败返回空数组，
// 绝不静默回退为扫描全部服务（2026-12-25 规范：范围不确定时拒绝修改）。
fn active_proxy_state_fresh() -> Value {
    #[cfg(target_os = "macos")]
    {
        if let Some(svc) = detect_active_service() {
            json!([service_proxy_state_raw(&svc)])
        } else {
            json!([])
        }
    }
    #[cfg(target_os = "linux")]
    {
        json!([service_proxy_state_raw("GNOME")])
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        json!([])
    }
}
#[allow(dead_code)] // 强制刷新路径：副作用操作在外部占用检查/开启前可直接调用，保证读的是实时主用服务
fn system_proxy_states_fresh(shared: &SharedState) -> Value {
    // 强制刷新主用服务缓存（有副作用的操作必须用实时默认路由，不能用旧缓存）
    let _ = active_service_name_fresh();
    let result = active_proxy_state_fresh();
    shared.lock_ui().proxy_cache = Some((now_ms(), result.clone()));
    result
}
fn system_proxy_states(shared: &SharedState) -> Value {
    {
        let sh = lock_bg(&shared);
        if let Some((t, v)) = &sh.ui.proxy_cache {
            if now_ms() - t < 5000 { return v.clone(); } // 5s缓存减少 networksetup 派生（普通 UI 查询可用）
        }
    }
    // 缓存未命中时等系统代理写操作完成再读，避免缓存住写一半的状态
    let _op = PROXY_OP_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    {
        let sh = lock_bg(&shared);
        if let Some((t, v)) = &sh.ui.proxy_cache {
            if now_ms() - t < 5000 { return v.clone(); }
        }
    }
    let result = active_proxy_state_raw();
    shared.lock_ui().proxy_cache = Some((now_ms(), result.clone()));
    result
}
fn is_ours(x: &Value, port: u64) -> bool {
    x.get("enabled").and_then(|v| v.as_bool()) == Some(true)
        && x.get("host").and_then(|v| v.as_str()) == Some("127.0.0.1")
        && x.get("port").and_then(|v| v.as_u64()) == Some(port)
}
// 实时探测当前主用网络服务（默认路由网卡 → networksetup -listnetworkserviceorder 的 Device 映射）。
// 2026-12-25 规范：识别失败返回 None，调用方必须拒绝修改；不再退化为“扫全部服务/随便挑一个物理网卡”。
fn detect_active_service() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        // 用绝对路径：GUI 进程（launchd 启动）的 PATH 不保证含 /sbin、/usr/sbin
        let (_, out) = run_cmd("/sbin/route", &["-n", "get", "default"]);
        let iface = out.lines().find_map(|l| l.trim().strip_prefix("interface:")).map(|s| s.trim().to_string()).unwrap_or_default();
        let (_, ord) = run_cmd("networksetup", &["-listnetworkserviceorder"]);
        let mut pairs: Vec<(String, String)> = Vec::new(); // (服务名, 网卡)
        let mut cur: Option<String> = None;
        for l in ord.lines() {
            let t = l.trim();
            if t.is_empty() { continue; }
            if t.starts_with('(') && !t.contains("Hardware Port") {
                if let Some(rp) = t.find(')') {
                    let name = t[rp + 1..].trim().to_string();
                    if !name.is_empty() { cur = Some(name); }
                }
            } else if let Some(c) = &cur {
                if let Some(di) = t.find("Device: ") {
                    let dev = t[di + 8..].trim_end_matches(')').trim().to_string();
                    if !dev.is_empty() { pairs.push((c.clone(), dev)); }
                    cur = None;
                }
            }
        }
        let is_virtual = |d: &str| ["utun", "lo", "ppp", "bridge"].iter().any(|p| d.starts_with(p));
        let pick = if !iface.is_empty() && !is_virtual(&iface) {
            pairs.iter().find(|(_, d)| *d == iface).map(|(s, _)| s.clone())
        } else { None };
        // 路由走 utun/VPN 时：按服务顺序找第一块 up 且有 IPv4 的物理网卡（仍需真实有 IP，不瞎猜）
        let pick = pick.or_else(|| {
            pairs.iter().find(|(_, d)| {
                if is_virtual(d) { return false; }
                let (_, o) = run_cmd("/sbin/ifconfig", &[d]);
                o.contains("inet ") && !o.contains("status: inactive")
            }).map(|(s, _)| s.clone())
        });
        pick
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}
static ACTIVE_SERVICE_CACHE: Mutex<Option<(i64, Option<String>)>> = Mutex::new(None);
// 普通 UI 查询允许 5 秒缓存；开启/关闭/让出等关键操作必须用 active_service_name_fresh() 实时探测。
fn active_service_name() -> Option<String> {
    if let Ok(g) = ACTIVE_SERVICE_CACHE.lock() {
        if let Some((t, v)) = &*g { if now_ms() - t < 5000 { return v.clone(); } }
    }
    active_service_name_fresh()
}
fn active_service_name_fresh() -> Option<String> {
    let pick = detect_active_service();
    if let Ok(mut g) = ACTIVE_SERVICE_CACHE.lock() { *g = Some((now_ms(), pick.clone())); }
    pick
}
// 主用服务系统代理归属：Ours=启用的协议全部指向本软件；Off=主用服务一个代理都未启用；
// Other=主用服务指向别的代理（其他软件改写、失效端口 7897 等，不能当“已关闭”忽略）；
// Unknown=无法识别主用服务（不扫描其他服务、不猜）。
#[derive(Clone, Debug, PartialEq)]
enum ProxyOwner { Ours, Off, Other(String), Unknown }
#[allow(dead_code)] // 兼容旧调用：仅供诊断/测试，主流程不再用“任意服务命中”判断归属
fn states_any_ours(states: &Value, port: u64) -> bool {
    states.as_array().map(|a| a.iter().any(|st| ["web","secure","socks"].iter().any(|k| st.get(k).map(|x| !x.is_null() && is_ours(x, port)).unwrap_or(false)))).unwrap_or(false)
}
fn proxy_owner(states: &Value, port: u64) -> ProxyOwner {
    let arr = states.as_array().cloned().unwrap_or_default();
    let Some(st) = arr.iter().find(|st| st.get("active").and_then(|v| v.as_bool()) == Some(true)) else {
        // 没有主用服务信息：返回 Unknown，由调用方拒绝修改/保守处理，不扫描其他服务
        return ProxyOwner::Unknown;
    };
    let items: Vec<(&str, &Value)> = ["web","secure","socks"].iter().filter_map(|k| st.get(*k).filter(|x| x.get("enabled").and_then(|v| v.as_bool()) == Some(true)).map(|x| (*k, x))).collect();
    if items.is_empty() { return ProxyOwner::Off; }
    if items.iter().all(|(_, x)| is_ours(x, port)) { return ProxyOwner::Ours; }
    let mut desc: Vec<String> = items.iter().filter(|(_, x)| !is_ours(x, port)).map(|(k, x)| {
        let host = x.get("host").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).unwrap_or("空");
        format!("{}:{}（{}）", host, x.get("port").and_then(|v| v.as_u64()).unwrap_or(0),
            match *k { "web" => "Web", "secure" => "HTTPS", _ => "SOCKS" })
    }).collect();
    desc.sort(); desc.dedup();
    ProxyOwner::Other(desc.join("、"))
}
fn proxy_is_ours(states: &Value, port: u64) -> bool { proxy_owner(states, port) == ProxyOwner::Ours }
// 2026-12-24 互斥：主用服务的系统代理若正被其他“活着”的代理软件占用（如 Clash Verge 的 127.0.0.1:7897 在监听），
// 列出占用的协议与端口。端口已无进程监听的失效残留（软件退出留下的死 7897）不算占用，允许本软件直接覆盖。
fn other_live_proxies(states: &Value, port: u64) -> Vec<String> {
    let mut out = Vec::new();
    for st in states.as_array().cloned().unwrap_or_default() {
        if st.get("active").and_then(|v| v.as_bool()) == Some(false) { continue; }
        for (kind, label) in [("web", "Web"), ("secure", "HTTPS"), ("socks", "SOCKS")] {
            if let Some(x) = st.get(kind) {
                if x.is_null() || x.get("enabled").and_then(|v| v.as_bool()) != Some(true) || is_ours(x, port) { continue; }
                let host = x.get("host").and_then(|v| v.as_str()).unwrap_or("");
                let p = x.get("port").and_then(|v| v.as_u64()).unwrap_or(0);
                if p > 0 && local_endpoint_alive(host, p as u16) {
                    out.push(format!("{} {}:{}", label, host, p));
                }
            }
        }
    }
    out.sort(); out.dedup(); out
}
// 其他代理软件（如 Clash Verge）的 TUN 是否正在接管流量（2026-12-25 增强）：
// 1) 候选必须是 UP 且带 inet/inet6 的 utun（排除本软件 198.20.0.1；空 utun、未 UP 不算）；
// 2) 判定接管：IPv4/IPv6 默认路由走它，或 IPv4 分流覆盖 >=90%，或 IPv6 有 default/大前缀路由走它；
// 3) 归属：198.18.0.0/15 fake-ip 段或存在其他代理进程 → 外部代理；仅连接系统 VPN 且无其他代理进程 → 不算；
//    归属未知但确实接管路由 → 保守按占用处理（避免 V2 抢占系统代理/路由）。
fn foreign_tun_takeover(ifconfig: &str, netstat4: &str, netstat6: &str, route4_default: &str,
    route6_default: &str, vpn_connected: bool, other_proxy_running: bool) -> Option<String> {
    // (接口名, 非本软件 IPv4, 全局 IPv6, UP, 本软件自身接口)
    let mut cands: Vec<(String, bool, bool, bool, bool)> = Vec::new();
    let mut cur = String::new();
    for line in ifconfig.lines() {
        if !line.starts_with(char::is_whitespace) {
            cur = line.split(':').next().unwrap_or("").to_string();
            if cur.starts_with("utun") {
                cands.push((cur.clone(), false, false, line.contains("UP"), false));
            }
        } else if cur.starts_with("utun") {
            if let Some(c) = cands.last_mut() {
                if line.contains("inet 198.20.0.1") { c.4 = true; }
                else if line.contains("inet ") { c.1 = true; }
                if line.contains("inet6 ") && !line.contains("inet6 fe80") && !line.contains("inet6 ::1") { c.2 = true; }
            }
        }
    }
    let iface_of = |out: &str| out.lines().find_map(|l| l.trim().strip_prefix("interface:")).map(|s| s.trim().to_string());
    let r4 = iface_of(route4_default);
    let r6 = iface_of(route6_default);
    for (iface, has_v4, has_v6, up, ours) in cands {
        // 本软件 utun 即使启用 IPv6/拥有全局 IPv6 地址，也不能被误判成外部接管。
        if ours || !up || (!has_v4 && !has_v6) { continue; }
        // IPv4 分流覆盖
        let mut cov4: u64 = 0;
        let mut seen4: Vec<&str> = Vec::new();
        for line in netstat4.lines() {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() < 4 || !cols.iter().any(|c| *c == iface) { continue; }
            let dest = cols[0];
            if seen4.contains(&dest) { continue; }
            let prefix: u32 = match dest.split_once('/') {
                Some((_, p)) => match p.parse() { Ok(v) => v, Err(_) => continue },
                None => {
                    if dest.chars().all(|c| c.is_ascii_digit() || c == '.') && dest.contains(|c: char| c.is_ascii_digit()) {
                        (dest.split('.').count() as u32) * 8
                    } else { continue; }
                }
            };
            if prefix == 0 || prefix > 16 { continue; }
            seen4.push(dest);
            cov4 += 1u64 << (32 - prefix);
        }
        let broad4 = cov4 * 10 >= (1u64 << 32) * 9;
        // IPv6 默认/大前缀路由
        let mut v6_routed = false;
        for line in netstat6.lines() {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() < 4 || !cols.iter().any(|c| *c == iface) { continue; }
            let dest = cols[0];
            if dest == "default" || dest == "::/0" { v6_routed = true; break; }
            if let Some((_, p)) = dest.split_once('/') {
                if let Ok(prefix) = p.parse::<u32>() { if prefix <= 48 { v6_routed = true; break; } }
            }
        }
        let takes = r4.as_deref() == Some(iface.as_str())
            || r6.as_deref() == Some(iface.as_str())
            || broad4
            || (has_v6 && v6_routed);
        if !takes { continue; }
        // 候选接口自身是否 198.18.0.0/15（Clash Verge TUN 典型 fake-ip 段）
        let mut fake_ip_style = false;
        let mut in_block = false;
        for line in ifconfig.lines() {
            if !line.starts_with(char::is_whitespace) {
                in_block = line.starts_with(&format!("{}:", iface));
            } else if in_block && line.contains("inet 198.18.") {
                fake_ip_style = true; break;
            }
        }
        if fake_ip_style || other_proxy_running { return Some(iface); }
        if vpn_connected { return None; } // 系统 VPN 的 utun 不算外部代理
        return Some(format!("{}（未知 utun，按外部接管处理）", iface));
    }
    None
}

fn tun_ipv6_routes_on_iface(netstat6: &str, route6: &str, iface: &str) -> bool {
    if route6.lines().any(|l| l.trim() == format!("interface: {}", iface)) { return true; }
    netstat6.lines().any(|line| {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 4 || !cols.iter().any(|c| *c == iface) { return false; }
        let dest = cols[0];
        if dest == "default" || dest == "::/0" { return true; }
        dest.split_once('/').and_then(|(_, p)| p.parse::<u32>().ok()).map(|prefix| prefix <= 48).unwrap_or(false)
    })
}
fn own_tun_iface(ifconfig: &str) -> Option<String> {
    let mut current = String::new();
    for line in ifconfig.lines() {
        if !line.starts_with(char::is_whitespace) { current = line.split(':').next().unwrap_or("").to_string(); }
        else if current.starts_with("utun") && line.contains("inet 198.20.0.1") { return Some(current); }
    }
    None
}

fn foreign_tun_takeover_system() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let (_, ifc) = run_cmd("/sbin/ifconfig", &[]);
        let (_, ns4) = run_cmd("/usr/sbin/netstat", &["-rn", "-f", "inet"]);
        let (_, ns6) = run_cmd("/usr/sbin/netstat", &["-rn", "-f", "inet6"]);
        let (_, rt4) = run_cmd("/sbin/route", &["-n", "get", "8.8.8.8"]);
        let (_, rt6) = run_cmd("/sbin/route", &["-n", "get", "2001:4860:4860::8888"]);
        let (_, nc) = run_cmd("/usr/sbin/scutil", &["--nc", "list"]);
        let vpn_connected = nc.lines().any(|l| l.contains("Connected"));
        let (_, psout) = run_cmd("/bin/ps", &["-axo", "command="]);
        let other_proxy_running = psout.lines().any(|l| {
            let low = l.to_lowercase();
            low.contains("verge-mihomo") || low.contains("clash-verge") || low.contains("clash verge")
                || (low.contains("mihomo") && !low.contains("vueclashmimo"))
        });
        foreign_tun_takeover(&ifc, &ns4, &ns6, &rt4, &rt6, vpn_connected, other_proxy_running)
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}
// V2 与 Clash Verge 等其他代理软件必须互斥：对方正在使用系统代理（主用服务指向活着的外部端口）
// 或对方 TUN 正在接管流量时，本软件拒绝打开系统代理/TUN，已打开的则让出，绝不抢、不改对方设置。
fn foreign_occupancy(shared: &SharedState) -> Option<String> {
    let port = state_port(shared);
    let states = active_proxy_state_fresh();
    let live = other_live_proxies(&states, port);
    if !live.is_empty() {
        return Some(format!("其他代理软件正在使用系统代理（{}）", live.join("、")));
    }
    if let Some(u) = foreign_tun_takeover_system() {
        return Some(format!("其他代理软件的 TUN 正在接管流量（{}）", u));
    }
    None
}
// 看门狗专用轻量读：只查主用服务的 3 个代理（3 次 networksetup -get，~50ms），不扫全部服务
fn active_proxy_state_raw() -> Value {
    #[cfg(target_os = "macos")]
    {
        if let Some(svc) = active_service_name() {
            json!([service_proxy_state_raw(&svc)])
        } else {
            json!([])
        }
    }
    #[cfg(target_os = "linux")]
    {
        json!([service_proxy_state_raw("GNOME")])
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        json!([])
    }
}
fn state_port(shared: &SharedState) -> u64 {
    // 纯 data 域读：只锁 data，不再全锁四域（2026-12-27 拆锁核对，lock_data 此前零调用）
    shared.lock_data().state.get("port").and_then(|v| v.as_u64()).unwrap_or(MIXED_PORT as u64)
}
// 系统代理指向本机端口时先探一下是否真有进程在监听：别的代理软件（Clash Verge 等）
// 退出后常在系统设置里留下失效的 127.0.0.1:7897。若把它当“另一个代理正在管网络”，
// V2 开系统代理会被接管确认拦住，关掉 V2 若再还原回这个死端口，整机 HTTP 全打不开
// （用户反馈：系统代理无法打开/关闭、无法上网）。本机死端口不算冲突，V2 直接覆盖。
fn local_endpoint_alive(host: &str, port: u16) -> bool {
    let h = host.trim();
    if port == 0 { return false; }
    if h != "127.0.0.1" && h != "localhost" && h != "::1" { return true; } // 非本机地址无法廉价探测，按活着算
    let addr: std::net::SocketAddr = if h == "::1" { format!("[::1]:{}", port) } else { format!("127.0.0.1:{}", port) }.parse().unwrap_or_else(|_| ([127,0,0,1], port).into());
    std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(250)).is_ok()
}
#[allow(dead_code)] // 冲突检测统一入口（仅主用服务）；主流程用 foreign_occupancy，保留给诊断/测试
fn detect_conflict(shared: &SharedState) -> (Value, Vec<Value>) {
    // 统一范围：只检查当前主用服务（system_proxy_states 已是主用服务单条；主用识别失败为空数组）
    let states = system_proxy_states(shared);
    let port = state_port(shared);
    let mut conflicts = Vec::new();
    for st in states.as_array().cloned().unwrap_or_default() {
        if st.get("active").and_then(|v| v.as_bool()) == Some(false) { continue; }
        for k in ["web", "secure", "socks"] {
            if let Some(x) = st.get(k) {
                let enabled = x.get("enabled").and_then(|v| v.as_bool()) == Some(true);
                let p = x.get("port").and_then(|v| v.as_u64()).unwrap_or(0);
                let host = x.get("host").and_then(|v| v.as_str()).unwrap_or("");
                if enabled && p > 0 && !is_ours(x, port) && local_endpoint_alive(host, p as u16) {
                    conflicts.push(json!({"service": st.get("service"), "kind": k, "host": x.get("host"), "port": p}));
                }
            }
        }
    }
    (states, conflicts)
}
fn kind_ours(st: &Value, kind: &str, port: u64) -> bool {
    st.get(kind).map(|x| !x.is_null() && is_ours(x, port)).unwrap_or(false)
}
// 回滚本次开启过程中实际写过的协议：仍指向本软件端口的还原接管前原值（死端口/未启用则关闭），
// 不碰对方软件后写入的值。
fn rollback_written_service(svc: &str, kinds: &[&'static str], port: u64, previous: &Value) {
    if kinds.is_empty() || svc.is_empty() { return; }
    let st = service_proxy_state_raw(svc);
    for (kind, set_cmd, state_cmd) in [("web", "-setwebproxy", "-setwebproxystate"), ("secure", "-setsecurewebproxy", "-setsecurewebproxystate"), ("socks", "-setsocksfirewallproxy", "-setsocksfirewallproxystate")] {
        if kinds.contains(&kind) && kind_ours(&st, kind, port) {
            let prev = previous.get(kind).cloned().unwrap_or(Value::Null);
            match previous_proxy_restorable(&prev, port) {
                Some((host, p)) => {
                    run_cmd("networksetup", &[set_cmd, svc, &host, &p.to_string()]);
                    run_cmd("networksetup", &[state_cmd, svc, "on"]);
                }
                None => { run_cmd("networksetup", &[state_cmd, svc, "off"]); }
            }
        }
    }
}
// 按租约释放旧服务上的本软件代理项并还原其接管前值（切换主用服务时用）
fn release_lease_entries(lease: &ProxyLease) -> Result<(), String> {
    restore_lease_entries(lease).map(|_| ())
}
// 释放租约并还原接管前系统代理：只处理租约服务里当前仍指向本软件端口的协议；
// 接管前原值可还原（启用且非本机死端口）就写回原 host/port 并开启，否则关闭该协议。
// 已被其他软件改写（如 7897）的项一律不碰。返回实际还原的协议名。
fn restore_lease_entries(lease: &ProxyLease) -> Result<Vec<String>, String> {
    if lease.service.is_empty() { return Ok(Vec::new()); }
    let lp = lease.port as u64;
    let st = service_proxy_state_raw(&lease.service);
    let mut actions: Vec<(&str, &str, &str, Option<(String, u64)>)> = Vec::new();
    for (kind, set_cmd, state_cmd, label) in [
        ("web", "-setwebproxy", "-setwebproxystate", "Web"),
        ("secure", "-setsecurewebproxy", "-setsecurewebproxystate", "HTTPS"),
        ("socks", "-setsocksfirewallproxy", "-setsocksfirewallproxystate", "SOCKS"),
    ] {
        if !lease.has(kind) || !kind_ours(&st, kind, lp) { continue; }
        let prev = lease.previous.get(kind).cloned().unwrap_or(Value::Null);
        actions.push((set_cmd, state_cmd, label, previous_proxy_restorable(&prev, lp)));
    }
    let restored: Vec<String> = actions.iter().filter(|a| a.3.is_some()).map(|a| a.2.to_string()).collect();
    // 三协议并行还原/关闭，避免关闭系统代理串行 networksetup 变慢
    std::thread::scope(|sc| {
        for (set_cmd, state_cmd, _, prev) in &actions {
            let svc = &lease.service;
            sc.spawn(move || match prev {
                Some((host, port)) => {
                    run_cmd("networksetup", &[set_cmd, svc, host, &port.to_string()]);
                    run_cmd("networksetup", &[state_cmd, svc, "on"]);
                }
                None => { run_cmd("networksetup", &[state_cmd, svc, "off"]); }
            });
        }
    });
    // bypass 域名：当前仍是本软件写入的那组才还原接管前那组，别人改过的不碰
    if !lease.previous_bypass.is_empty() {
        let (_, out) = run_cmd("networksetup", &["-getproxybypassdomains", &lease.service]);
        if parse_bypass_domains(&out) == vec!["localhost".to_string(), "127.0.0.1".to_string(), "*.local".to_string()] {
            let mut args: Vec<&str> = vec!["-setproxybypassdomains", &lease.service];
            args.extend(lease.previous_bypass.iter().map(|s| s.as_str()));
            run_cmd("networksetup", &args);
        }
    }
    let after = service_proxy_state_raw(&lease.service);
    let residual: Vec<&str> = [("web", "Web"), ("secure", "HTTPS"), ("socks", "SOCKS")].iter()
        .filter(|(k, _)| lease.has(k) && kind_ours(&after, k, lp)).map(|(_, l)| *l).collect();
    if !residual.is_empty() {
        return Err(format!("租约服务 {} 上仍有本软件代理项（{}）未关闭/还原", lease.service, residual.join("/")));
    }
    Ok(restored)
}
fn set_system_proxy(shared: &SharedState, on: bool) -> Result<String, String> {
    let _op = PROXY_OP_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    { shared.lock_ui().proxy_cache = None; }
    let port = state_port(shared);
    #[cfg(target_os = "macos")]
    {
        if !on {
            // 关闭只处理“指向本软件端口”的 (服务, 协议)（2026-12-25 规范）并还原接管前原值：
            // 只处理租约记录的服务/协议，不扫描全部服务、不清理其他网卡旧遗留；
            // 已被 Clash Verge 改为 7897 的保持不动（旧版残留交给 proxy-leftovers 诊断 + 用户确认清理）。
            let lease = shared.lock_runtime().proxy_lease.clone();
            let Some(lease) = lease else {
                return Ok("未持有系统代理租约，未修改任何网络服务".into());
            };
            if lease.service.is_empty() {
                shared.lock_runtime().proxy_lease = None;
                return Ok("租约服务为空，未修改任何网络服务".into());
            }
            let svc = lease.service.clone();
            let lp = lease.port as u64;
            let before = service_proxy_state_raw(&svc);
            let touched = ["web", "secure", "socks"].iter().any(|k| lease.has(k) && kind_ours(&before, k, lp));
            // 关闭 = 还原接管前状态：仍指向本软件的项写回接管前原值（死端口/未启用则关闭），
            // 已被其他软件改写的项不碰；restore 内部回读确认无本软件残留，失败保留租约待重试。
            let restored = restore_lease_entries(&lease)
                .map_err(|e| format!("关闭系统代理后租约服务 {} 仍指向 127.0.0.1:{}（{}，可能权限不足或被其他软件改回）", svc, lp, e))?;
            shared.lock_runtime().proxy_lease = None;
            return Ok(if !restored.is_empty() {
                format!("macOS 系统代理已关闭并还原接管前设置（服务 {}，还原 {}）", svc, restored.join("/"))
            } else if touched {
                format!("macOS 系统代理已关闭（仅释放租约服务 {}，接管前无可还原的启用项）", svc)
            } else {
                format!("租约服务 {} 上的本软件代理已不存在（可能已被其他软件改写），未关闭其他设置", svc)
            });
        }
        // 开启（只写当前主用网络服务；2026-12-25 规范，绝不遍历所有服务）
        let Some(svc0) = active_service_name_fresh() else {
            return Err("无法识别当前主用网络服务，未修改任何系统代理设置（不回退为操作全部服务）".into());
        };
        let ps = port.to_string();
        // 接管前快照：写入前先记下主用服务原代理值与 bypass，关系统代理/退出时还原；
        // 同服务已有租约（端口变更重应用）保留最初快照，不被本软件当前值覆盖。
        let (previous, previous_bypass) = {
            let old = shared.lock_runtime().proxy_lease.clone();
            match old {
                Some(old) if old.service == svc0 && !old.previous.is_null() => (old.previous, old.previous_bypass),
                _ => {
                    let prev = service_proxy_state_raw(&svc0);
                    let (_, out) = run_cmd("networksetup", &["-getproxybypassdomains", &svc0]);
                    (prev, parse_bypass_domains(&out))
                }
            }
        };
        let mut wrote_kinds: Vec<&'static str> = Vec::new();
        let mut last = String::new();
        for attempt in 0..4 {
            // 写入前强制刷新默认路由/主用服务；期间变了立刻停止并回滚旧服务上的本次写入
            match active_service_name_fresh() {
                Some(s) if s == svc0 => {}
                Some(s) => {
                    rollback_written_service(&svc0, &wrote_kinds, port, &previous);
                    return Err(format!("主用网络服务在操作期间发生变化（{} → {}），已取消并回滚本软件对旧服务的写入", svc0, s));
                }
                None => {
                    rollback_written_service(&svc0, &wrote_kinds, port, &previous);
                    return Err("操作期间无法识别当前主用网络服务，已取消并回滚本软件写入".into());
                }
            }
            let st = service_proxy_state_raw(&svc0);
            let live = other_live_proxies(&json!([st]), port);
            if !live.is_empty() {
                rollback_written_service(&svc0, &wrote_kinds, port, &previous);
                return Err(format!("当前主用服务 {} 正被其他代理软件占用（{}），未覆盖其设置", svc0, live.join("、")));
            }
            let mut changed = false;
            for (kind, set_proxy, set_state) in [
                ("web", "-setwebproxy", "-setwebproxystate"),
                ("secure", "-setsecurewebproxy", "-setsecurewebproxystate"),
                ("socks", "-setsocksfirewallproxy", "-setsocksfirewallproxystate"),
            ] {
                if !kind_ours(&st, kind, port) {
                    run_cmd("networksetup", &[set_proxy, &svc0, "127.0.0.1", &ps]);
                    run_cmd("networksetup", &[set_state, &svc0, "on"]);
                    if !wrote_kinds.contains(&kind) { wrote_kinds.push(kind); }
                    changed = true;
                }
            }
            if changed { run_cmd("networksetup", &["-setproxybypassdomains", &svc0, "localhost", "127.0.0.1", "*.local"]); }
            // 写入后再次确认主用服务没有变化，变了就回滚不能把代理留在错误服务上
            match active_service_name_fresh() {
                Some(s) if s == svc0 => {}
                other => {
                    rollback_written_service(&svc0, &wrote_kinds, port, &previous);
                    return Err(format!("主用网络服务在写入过程中发生变化（{} 已不再主用，当前 {}），已回滚本软件写入",
                        svc0, other.unwrap_or_else(|| "无法识别".into())));
                }
            }
            let after = service_proxy_state_raw(&svc0);
            let all_ours = ["web", "secure", "socks"].iter().all(|k| kind_ours(&after, k, port));
            if all_ours {
                // 新租约成功：若旧租约在另一个服务上，按租约安全释放旧服务（不扫描其他服务）
                let old = shared.lock_runtime().proxy_lease.clone();
                if let Some(old) = old {
                    if old.service != svc0 && old.service != "GNOME" {
                        if let Err(e) = release_lease_entries(&old) {
                            push_log(shared, &format!("level=warning 切换主用服务后释放旧租约服务 {} 失败：{}", old.service, e));
                        }
                    }
                }
                let gen = shared.lock_runtime().run.generation;
                let mut lease = ProxyLease::from_state(svc0.clone(), "127.0.0.1".into(), port as u16, gen, &after);
                lease.previous = previous.clone();
                lease.previous_bypass = previous_bypass.clone();
                shared.lock_runtime().proxy_lease = Some(lease);
                return Ok(format!("macOS 系统代理已开启（仅主用网络服务 {}）", svc0));
            }
            last = match proxy_owner(&json!([after]), port) {
                ProxyOwner::Other(d) => d,
                ProxyOwner::Off => "主用服务代理未启用".into(),
                ProxyOwner::Ours => "未知".into(),
                ProxyOwner::Unknown => "无法识别主用服务".into(),
            };
            if attempt < 3 { std::thread::sleep(Duration::from_millis(200)); }
        }
        rollback_written_service(&svc0, &wrote_kinds, port, &previous);
        return Err(format!("系统代理写入后回读主用服务 {} 未全部指向 127.0.0.1:{}（当前 {}），已取消并回滚本次写入", svc0, port, last));
    }
    #[cfg(target_os = "linux")]
    {
        if !on {
            let lease = shared.lock_runtime().proxy_lease.clone();
            let Some(lease) = lease else { return Ok("未持有系统代理租约，未修改系统代理".into()); };
            let st = service_proxy_state_raw(&lease.service);
            let mut restored = false;
            if lease.web && kind_ours(&st, "web", lease.port as u64) {
                let prev = lease.previous.get("web").cloned().unwrap_or(Value::Null);
                match previous_proxy_restorable(&prev, lease.port as u64) {
                    Some((host, p)) => {
                        run_cmd("gsettings", &["set", "org.gnome.system.proxy", "mode", "manual"]);
                        for t in ["http", "https", "socks"] {
                            let schema = format!("org.gnome.system.proxy.{}", t);
                            run_cmd("gsettings", &["set", &schema, "host", &host]);
                            run_cmd("gsettings", &["set", &schema, "port", &p.to_string()]);
                        }
                        restored = true;
                    }
                    None => { run_cmd("gsettings", &["set", "org.gnome.system.proxy", "mode", "none"]); }
                }
            }
            shared.lock_runtime().proxy_lease = None;
            return Ok(if restored { "系统代理已关闭并还原接管前设置（GNOME）".into() } else { "系统代理已关闭（仅释放租约服务 GNOME）".into() });
        }
        let previous = {
            let old = shared.lock_runtime().proxy_lease.clone();
            match old {
                Some(old) if old.service == "GNOME" && !old.previous.is_null() => old.previous,
                _ => service_proxy_state_raw("GNOME"),
            }
        };
        run_cmd("gsettings", &["set", "org.gnome.system.proxy", "mode", "manual"]);
        for t in ["http", "https", "socks"] {
            run_cmd("gsettings", &["set", &format!("org.gnome.system.proxy.{}", t), "host", "127.0.0.1"]);
            run_cmd("gsettings", &["set", &format!("org.gnome.system.proxy.{}", t), "port", &port.to_string()]);
        }
        let st = service_proxy_state_raw("GNOME");
        if !kind_ours(&st, "web", port) {
            run_cmd("gsettings", &["set", "org.gnome.system.proxy", "mode", "none"]);
            return Err("系统代理写入后回读不是 127.0.0.1，已回滚".into());
        }
        let gen = shared.lock_runtime().run.generation;
        let mut lease = ProxyLease::from_state("GNOME".into(), "127.0.0.1".into(), port as u16, gen, &st);
        lease.previous = previous;
        shared.lock_runtime().proxy_lease = Some(lease);
        return Ok("系统代理已开启（GNOME）".into());
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        Ok("此平台系统代理未实现（Windows 待补），终端注入可用".into())
    }
}
const MARK: &str = "# >>> vueclashmimo-gptv1 >>>";
const MARK_END: &str = "# <<< vueclashmimo-gptv1 <<<";
// 本软件注入的签名行（四变量同行、127.0.0.1 同端口）：标记被手工删掉、只剩这一行时也能认出并清掉；
// 用户自己写的单变量行（如 export http_proxy=http://127.0.0.1:7897）不是此签名，绝不误删。
fn is_terminal_env_signature_line(line: &str) -> bool {
    let t = line.trim();
    t.starts_with("export http_proxy=http://127.0.0.1:")
        && t.contains(" https_proxy=http://127.0.0.1:")
        && t.contains(" all_proxy=socks5://127.0.0.1:")
        && t.contains(" no_proxy=localhost,127.0.0.1")
}
// 剥掉全部注入：多组标记块、缺 END 的残缺块、孤儿 END、只剩签名行（旧端口如 47617）都清干净。
// 残缺块（缺 END）只删块内的签名行，遇到非签名行视为块已结束并保留——绝不把后面的用户内容整段吞掉。
#[cfg(test)]
fn strip_terminal_env_block(txt: &str) -> String { strip_terminal_env_block_except(txt, &[]) }
fn strip_terminal_env_block_except(txt: &str, preserve: &[String]) -> String {
    let mut out = String::with_capacity(txt.len());
    let mut in_block = false;
    for line in txt.split_inclusive('\n') {
        let t = line.trim();
        if t == MARK { in_block = true; continue; }
        if t == MARK_END { in_block = false; continue; }
        // 接管前签名行（已还原或待还原）豁免：清本软件注入时绝不误删接管前配置
        if preserve.iter().any(|p| p.trim() == t) { out.push_str(line); continue; }
        if in_block {
            if is_terminal_env_signature_line(line) { continue; }
            in_block = false;
        }
        if is_terminal_env_signature_line(line) { continue; }
        out.push_str(line);
    }
    out
}
// 接管前系统代理某协议是否值得还原：原值启用、host/port 有效、不是本软件端口、
// 且不是本机死端口（还原死端口会整机断网，旧逻辑删除快照正是为此；死端口只关闭）。
fn previous_proxy_restorable(prev: &Value, our_port: u64) -> Option<(String, u64)> {
    if prev.get("enabled").and_then(|v| v.as_bool()) != Some(true) { return None; }
    let host = prev.get("host").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let port = prev.get("port").and_then(|v| v.as_u64()).unwrap_or(0);
    if host.is_empty() || port == 0 || port > 65535 { return None; }
    if host == "127.0.0.1" && port == our_port { return None; }
    if !local_endpoint_alive(&host, port as u16) { return None; }
    Some((host, port))
}
fn parse_bypass_domains(out: &str) -> Vec<String> {
    out.lines().map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && !s.starts_with("There aren"))
        .collect()
}
fn set_terminal_env(shared: &SharedState, on: bool) -> String {
    let port = state_port(shared);
    let block = format!("{}\nexport http_proxy=http://127.0.0.1:{} https_proxy=http://127.0.0.1:{} all_proxy=socks5://127.0.0.1:{} no_proxy=localhost,127.0.0.1,*.local,*.baidu.com,*.bdstatic.com,*.qq.com,*.tencent.com,*.aliyun.com,*.taobao.com,*.163.com,*.bilibili.com,*.weibo.com,*.zhihu.com,*.jd.com,*.cn\n{}\n",
        MARK, port, port, port, MARK_END);
    let mut errors: Vec<String> = Vec::new();
    let mut restored_previous = false;
    for f in [home_dir().join(".zshrc"), home_dir().join(".bashrc")] {
        let existed = f.exists();
        // 关闭时文件不存在就跳过：不再为“清除”凭空创建空的 .zshrc/.bashrc
        if !on && !existed { continue; }
        let file_name = f.file_name().and_then(|n| n.to_str()).unwrap_or("rc").to_string();
        // 读失败绝不按空文件覆盖用户 rc（旧写法 unwrap_or_default 会把 .zshrc 截空）
        let original = match std::fs::read_to_string(&f) {
            Ok(t) => t,
            Err(_) if !existed => String::new(),
            Err(_) => { errors.push(f.display().to_string()); continue; }
        };
        // 接管前快照：注入前已有的非本端口签名行记下来，关闭/退出时还原（只记第一次，不被本软件行覆盖）
        if on {
            let ours = format!("127.0.0.1:{} ", port);
            let mut rt = shared.lock_runtime();
            // 只捕获标记块外的签名行：块内是本软件注入（端口变更时的旧端口行也在块内，不误记为接管前）
            let mut in_our_block = false;
            for line in original.lines() {
                let t = line.trim().to_string();
                if t == MARK { in_our_block = true; continue; }
                if t == MARK_END { in_our_block = false; continue; }
                if !in_our_block && is_terminal_env_signature_line(line) && !t.contains(&ours)
                    && !rt.terminal_previous.iter().any(|(n, l)| n == &file_name && l == &t) {
                    rt.terminal_previous.push((file_name.clone(), t));
                }
            }
        }
        let preserve: Vec<String> = shared.lock_runtime().terminal_previous.iter()
            .filter(|(n, _)| n == &file_name).map(|(_, l)| l.clone()).collect();
        let mut txt = strip_terminal_env_block_except(&original, &preserve);
        if on {
            if !txt.is_empty() && !txt.ends_with('\n') { txt.push('\n'); }
            txt.push_str(&block);
        } else {
            // 关系统代理/退出：清本软件注入后还原接管前签名行（没有则纯清除，不残留本软件端口）
            for line in &preserve {
                if !txt.lines().any(|l| l.trim() == line.trim()) {
                    if !txt.is_empty() && !txt.ends_with('\n') { txt.push('\n'); }
                    txt.push_str(line);
                    txt.push('\n');
                    restored_previous = true;
                }
            }
        }
        if txt == original { continue; } // 已是目标状态：不碰 rc、不刷备份
        // 符号链接 rc 写穿到真实文件，保留链接与原权限；备份 + 原子写（tmp + rename）
        let target = std::fs::canonicalize(&f).unwrap_or_else(|_| f.clone());
        if existed { let _ = std::fs::copy(&target, PathBuf::from(format!("{}.vueclashmimo-gptv1.bak", target.display()))); }
        let tmp = target.with_file_name(format!("{}.tmp-{}", target.file_name().and_then(|n| n.to_str()).unwrap_or("rc"), std::process::id()));
        let mut ok = std::fs::write(&tmp, txt.as_bytes()).is_ok();
        if ok {
            if let Ok(m) = std::fs::metadata(&target) { let _ = std::fs::set_permissions(&tmp, m.permissions()); }
            ok = std::fs::rename(&tmp, &target).is_ok();
        }
        if !ok { let _ = std::fs::remove_file(&tmp); errors.push(f.display().to_string()); continue; }
        // 回读验证：开启须含完整标记块；关闭须无本软件注入（接管前行豁免）
        match std::fs::read_to_string(&target) {
            Ok(back) => {
                let good = if on { back.contains(&block) } else { strip_terminal_env_block_except(&back, &preserve) == back };
                if !good { errors.push(f.display().to_string()); }
            }
            Err(_) => errors.push(f.display().to_string()),
        }
    }
    if errors.is_empty() {
        if on { "终端环境变量已注入（新开终端生效）".into() }
        else if restored_previous { "终端环境变量已清除并还原接管前设置".into() }
        else { "终端环境变量已清除".into() }
    } else if on {
        format!("终端环境变量注入失败（{}），请检查文件写权限后再试", errors.join("、"))
    } else {
        format!("终端环境变量清除失败（{}），请检查文件写权限后手动删除标记块", errors.join("、"))
    }
}
// 关 TUN 时清终端注入：系统代理仍开启时注入指向当前端口、是正在用的配置不是残留，保留；
// 系统代理未开启则清注入并还原接管前行，绝不残留本软件端口（如 47617）。
fn clear_terminal_env_unless_proxy_active(shared: &SharedState, reason: &str) -> String {
    if shared.lock_runtime().run.desired_proxy() {
        return format!("{}：系统代理仍开启，终端注入保留（指向当前端口，非残留）", reason);
    }
    let note = set_terminal_env(shared, false);
    push_log(shared, &format!("{}：{}", reason, note));
    note
}

