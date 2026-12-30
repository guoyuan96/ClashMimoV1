// ---- 订阅下载 / 测速 / 代理 IP / 硬件信息 ----
// 安全项4（2026-12-27 审计修复）：订阅只许 https；SSRF 内网拦截（localhost/私网/
// 链路本地/CGNAT/保留段一律拒绝，IP 字面量与域名解析结果都查，重定向每一跳重查）；
// 解析出的公网 IP 钉住（resolve_to_addrs）防 DNS rebinding 二次解析换内网；
// 错误信息只带域名、绝不带完整 URL（订阅链接含 token，进日志/界面即泄露）。
fn is_public_ip(ip: std::net::IpAddr) -> bool {
    use std::net::IpAddr;
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            !(v4.is_private() || v4.is_loopback() || v4.is_link_local() || v4.is_multicast()
                || v4.is_broadcast() || v4.is_unspecified()
                || (o[0] == 192 && o[1] == 0 && o[2] == 2) || (o[0] == 198 && o[1] == 51 && o[2] == 100)
                || (o[0] == 203 && o[1] == 0 && o[2] == 113) // 文档段 TEST-NET-1/2/3
                || o[0] == 0 || o[0] >= 240
                || (o[0] == 100 && (64..=127).contains(&o[1])) // CGNAT 100.64.0.0/10
                || (o[0] == 198 && (o[1] == 18 || o[1] == 19 || o[1] == 20)) // 基准 198.18.0.0/15 + 本版 fake-ip 198.20.0.0/16，非公网
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)) // 192.0.0.0/24 保留
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() { return is_public_ip(IpAddr::V4(v4)); }
            let seg = v6.segments();
            !(v6.is_loopback() || v6.is_unspecified() || v6.is_multicast()
                || (seg[0] & 0xfe00) == 0xfc00 // ULA fc00::/7
                || (seg[0] & 0xffc0) == 0xfe80 // 链路本地 fe80::/10
                || (seg[0] == 0x2001 && seg[1] == 0x0db8) // 文档段 2001:db8::/32
                || seg[0] == 0x2002) // 6to4 内嵌 IPv4，不给绕过机会
        }
    }
}
fn is_fake_ip(ip: std::net::IpAddr) -> bool {
    matches!(ip, std::net::IpAddr::V4(v4) if v4.octets()[0] == 198 && (v4.octets()[1] == 18 || v4.octets()[1] == 19))
}
struct ValidatedSubUrl { url: reqwest::Url, host: String, pinned: Vec<std::net::SocketAddr> }
// 手动 Debug 脱敏：url 含订阅 token，绝不打印完整 URL，只显示域名与钉住地址数
impl std::fmt::Debug for ValidatedSubUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ValidatedSubUrl")
            .field("host", &self.host)
            .field("pinned_count", &self.pinned.len())
            .finish_non_exhaustive()
    }
}
fn validate_subscription_url(raw: &str) -> Result<ValidatedSubUrl, String> {
    use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
    let url = reqwest::Url::parse(raw.trim()).map_err(|_| "订阅链接格式不对".to_string())?;
    if url.scheme() != "https" {
        return Err("订阅链接必须使用 https://（http 明文链接含 token 会被窃听，已拒绝）".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("订阅链接不允许带账号密码".into());
    }
    let host = url.host_str().ok_or("订阅链接缺少域名")?.to_string();
    let host_lc = host.trim_end_matches('.').to_ascii_lowercase();
    if host_lc == "localhost" || host_lc.ends_with(".localhost") || host_lc.ends_with(".local")
        || host_lc.ends_with(".internal") || host_lc.ends_with(".home.arpa") {
        return Err(format!("订阅链接域名 {} 指向本机/内网，已拒绝", host));
    }
    let port = url.port_or_known_default().unwrap_or(443);
    // IP 字面量（含 [::1] 写法）：直接查，不走 DNS
    if let Ok(ip) = host.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>() {
        if !is_public_ip(ip) {
            return Err(format!("订阅链接地址 {} 是本机/内网地址，已拒绝", host));
        }
        return Ok(ValidatedSubUrl { url, host, pinned: Vec::new() });
    }
    let addrs: Vec<SocketAddr> = (host_lc.as_str(), port).to_socket_addrs()
        .map_err(|e| format!("订阅域名 {} 解析失败：{}", host, e))?.collect();
    if addrs.is_empty() { return Err(format!("订阅域名 {} 解析不到地址", host)); }
    if addrs.iter().all(|a| is_fake_ip(a.ip())) {
        // TUN fake-ip 模式：系统解析只给 198.18/19 假地址。先用国内 DNS 直查真实 A 记录，
        // 查到就按真实 IP 校验+钉住；查不到（DNS 被 TUN 劫持）只能放行给内核按域名拨号，
        // 此时真实 IP 未校验——已知残余风险，见 BUG_LOG 安全项4。
        if let Some(real) = dns_resolve_a(&host_lc) {
            if !is_public_ip(real) {
                return Err(format!("订阅域名 {} 解析到内网/本机地址 {}，已拒绝", host, real));
            }
            return Ok(ValidatedSubUrl { url, host, pinned: vec![SocketAddr::new(real, port)] });
        }
        return Ok(ValidatedSubUrl { url, host, pinned: Vec::new() });
    }
    if let Some(bad) = addrs.iter().find(|a| !is_public_ip(a.ip())) {
        return Err(format!("订阅域名 {} 解析到内网/本机地址 {}，已拒绝", host, bad.ip()));
    }
    Ok(ValidatedSubUrl { url, host, pinned: addrs })
}
fn fetch_subscription(url: &str) -> Result<(String, String), String> {
    // 手动跟重定向：每一跳都重新走 https+SSRF 校验，防 302 跳内网/http 降级
    let mut current = url.trim().to_string();
    for hop in 0..=5 {
        let v = validate_subscription_url(&current)?;
        let mut builder = reqwest::blocking::Client::builder()
            .user_agent("clash-verge/v2.6.0")
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none());
        if !v.pinned.is_empty() { builder = builder.resolve_to_addrs(&v.host, &v.pinned); }
        let client = builder.build()
            .map_err(|e| format!("下载订阅失败（{}）：{}", v.host, e.without_url()))?;
        let mut resp = client.get(v.url.clone()).send()
            .map_err(|e| format!("下载订阅失败（{}）：{}", v.host, e.without_url()))?;
        if resp.status().is_redirection() {
            if hop == 5 { return Err("下载订阅失败：重定向次数过多".into()); }
            let loc = resp.headers().get(reqwest::header::LOCATION)
                .and_then(|x| x.to_str().ok()).ok_or("下载订阅失败：重定向缺少 Location")?;
            current = v.url.join(loc).map_err(|_| "订阅重定向地址格式不对".to_string())?.to_string();
            continue;
        }
        if !resp.status().is_success() {
            return Err(format!("下载订阅失败（{}）HTTP {}", v.host, resp.status().as_u16()));
        }
        let userinfo = resp.headers().get("subscription-userinfo")
            .and_then(|x| x.to_str().ok()).unwrap_or("").to_string();
        let mut buf = Vec::new();
        let mut chunk = [0u8; 65536];
        loop {
            let n = resp.read(&mut chunk)
                .map_err(|e| format!("下载订阅失败（{}）：{}", v.host, e))?;
            if n == 0 { break; }
            buf.extend_from_slice(&chunk[..n]);
            if buf.len() > 20 * 1024 * 1024 { return Err("订阅文件过大".into()); }
        }
        return Ok((String::from_utf8_lossy(&buf).to_string(), userinfo));
    }
    Err("下载订阅失败：重定向次数过多".into())
}
/// 解析 subscription-userinfo 头（upload/download/total/expire，字节/秒）。
/// 纯函数可单测；负数/非数字按 0，remaining 不为负；无头时全 0（界面显示 0，不假装有额度）。
fn parse_subscription_userinfo(userinfo: &str) -> Value {
    let get = |key: &str| -> f64 {
        userinfo.split(';').filter_map(|kv| kv.split_once('='))
            .find(|(k, _)| k.trim().eq_ignore_ascii_case(key))
            .and_then(|(_, v)| v.trim().parse::<f64>().ok())
            .filter(|n| n.is_finite() && *n > 0.0).unwrap_or(0.0)
    };
    let (upload, download, total) = (get("upload"), get("download"), get("total"));
    let used = upload + download;
    json!({"upload": upload, "downloadBytes": download, "used": used, "total": total,
      "remaining": if total > 0.0 { (total - used).max(0.0) } else { 0.0 },
      "expireAt": get("expire") as i64})
}
fn download_sub(url: &str) -> Result<Value, String> {
    let (text, userinfo) = fetch_subscription(url)?;
    let doc = parse_yaml(&text);
    let proxies = doc.as_ref().and_then(|d| d.get("proxies")).and_then(|v| v.as_array()).cloned().unwrap_or_default();
    if proxies.is_empty() {
        let t = text.trim();
        if t.len() > 100 && t.chars().all(|c| c.is_ascii_alphanumeric() || "+/= \n\r\t".contains(c)) {
            return Err("这是 base64 订阅格式，本软件只认 Clash YAML 格式（带 proxies: 节点列表）。在订阅站选 Clash 格式的链接再导入".into());
        }
        if ["vmess://","vless://","trojan://","ss://","hysteria2://","tuic://","anytls://"].iter().any(|p| t.lines().any(|l| l.starts_with(p))) {
            return Err("这是节点链接列表格式，本软件只认 Clash YAML 格式（带 proxies: 节点列表）。在订阅站选 Clash 格式的链接再导入".into());
        }
        return Err("下载到了但里面没有 proxies 节点列表，订阅不是 Clash YAML 格式".into());
    }
    let usage = parse_subscription_userinfo(&userinfo);
    let expire = usage.get("expireAt").and_then(|v| v.as_i64()).unwrap_or(0);
    let mut out = json!({"raw": text, "count": proxies.len(), "types": count_types(&proxies),
      "updated": local_now().format("%Y/%m/%d %H:%M:%S").to_string(),
      "updatedAt": now_ms(),
      "expire": if expire > 0 { chrono::DateTime::from_timestamp(expire, 0)
          .map(|d| d.with_timezone(&chrono::Local).format("%Y/%m/%d").to_string()).unwrap_or_default() } else { String::new() }});
    if let (Some(o), Some(u)) = (out.as_object_mut(), usage.as_object()) {
        for (k, v) in u { o.insert(k.clone(), v.clone()); }
    }
    // 配额/到期判定（真实服务商信号，不只是日志 403）：
    // ① 节点全被服务商替换成占位名（如「[Ghepler] 流量已用完」，server 127.0.0.1:1）
    // ② 用量头 total>0 且 used>=total（remaining 归零）
    // ③ 到期时间已过
    // 结果落到订阅对象 quotaExhausted/quotaNotice，供自动换节点与查 IP 提示使用；充值后刷新会自动清掉。
    let (quota_exhausted, quota_notice) = quota_state_from_sub(&proxies, &usage, chrono::Utc::now().timestamp());
    if let Some(o) = out.as_object_mut() {
        o.insert("quotaExhausted".into(), json!(quota_exhausted));
        o.insert("quotaNotice".into(), json!(quota_notice));
    }
    Ok(out)
}
/// 纯函数：从订阅节点列表与用量头判定订阅是否已用尽/到期。
fn quota_state_from_sub(proxies: &[Value], usage: &Value, now_secs: i64) -> (bool, String) {
    let names: Vec<&str> = proxies.iter().filter_map(|p| p.get("name").and_then(|v| v.as_str())).collect();
    let placeholders: Vec<&str> = names.iter().copied().filter(|n| is_quota_placeholder_name(n)).collect();
    let all_placeholder = !names.is_empty() && placeholders.len() == names.len();
    let total = usage.get("total").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let used = usage.get("used").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let expire_at = usage.get("expireAt").and_then(|v| v.as_i64()).unwrap_or(0);
    let usage_exhausted = total > 0.0 && used >= total;
    let expired = expire_at > 0 && now_secs > expire_at;
    if all_placeholder {
        let sample = placeholders.first().copied().unwrap_or("");
        let detail = if usage_exhausted {
            format!("已用 {} / 总量 {}", fmt_bytes(used), fmt_bytes(total))
        } else { format!("{} 个节点均为占位节点（{}）", names.len(), sample) };
        return (true, format!("订阅流量已用尽或已到期：{}；已暂停自动换节点，请到订阅站续费/重置流量", detail));
    }
    if usage_exhausted {
        return (true, format!("订阅流量已用尽：已用 {} / 总量 {}；已暂停自动换节点，请到订阅站续费/重置流量", fmt_bytes(used), fmt_bytes(total)));
    }
    if expired {
        let when = usage.get("expireAt").and_then(|v| v.as_i64())
            .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
            .map(|d| d.with_timezone(&chrono::Local).format("%Y/%m/%d").to_string()).unwrap_or_default();
        return (true, format!("订阅已到期（{}）；已暂停自动换节点，请到订阅站续费", when));
    }
    (false, String::new())
}
// 国内 DNS 直接解析（避开 fake-ip），给直连测速做 resolve 覆盖
fn dns_resolve_a(host: &str) -> Option<std::net::IpAddr> {
    use std::net::UdpSocket;
    for server in ["223.5.5.5:53", "119.29.29.29:53", "114.114.114.114:53"] {
        if host.is_empty() || host.len() > 253 || host.split('.').any(|p| p.is_empty() || p.len() > 63 || !p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')) { return None; }
        let sock = match UdpSocket::bind("0.0.0.0:0") { Ok(s) => s, Err(_) => continue };
        if sock.set_read_timeout(Some(Duration::from_secs(3))).is_err() || sock.connect(server).is_err() { continue; }
        let mut packet: Vec<u8> = vec![0x12, 0x34, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
        for part in host.split('.') { packet.push(part.len() as u8); packet.extend_from_slice(part.as_bytes()); }
        packet.extend_from_slice(&[0x00, 0x00, 0x01, 0x00, 0x01]);
        if sock.send(&packet).is_err() { continue; }
        let mut buf = [0u8; 2048];
        let n = match sock.recv(&mut buf) { Ok(n) => n, Err(_) => continue };
        let data = &buf[..n];
        if data.len() < 12 { continue; }
        let qd = u16::from_be_bytes([data[4], data[5]]) as usize;
        let an = u16::from_be_bytes([data[6], data[7]]) as usize;
        let mut pos = 12usize;
        let skip_name = |mut pos: usize, data: &[u8]| -> usize {
            loop {
                if pos >= data.len() { return pos; }
                let len = data[pos] as usize;
                if len == 0 { return pos + 1; }
                if len & 0xC0 == 0xC0 { return pos + 2; }
                pos += 1 + len;
            }
        };
        for _ in 0..qd { pos = skip_name(pos, data) + 4; }
        for _ in 0..an {
            pos = skip_name(pos, data);
            if pos + 10 > data.len() { break; }
            let rtype = u16::from_be_bytes([data[pos], data[pos + 1]]);
            let rdlen = u16::from_be_bytes([data[pos + 8], data[pos + 9]]) as usize;
            let rdata = pos + 10;
            if rtype == 1 && rdlen == 4 && rdata + 4 <= data.len() {
                let ip = std::net::Ipv4Addr::new(data[rdata], data[rdata + 1], data[rdata + 2], data[rdata + 3]);
                let s = ip.to_string();
                let private = s.starts_with("198.18.") || s.starts_with("198.19.") || s.starts_with("198.20.") || s.starts_with("10.")
                    || s.starts_with("127.") || s.starts_with("192.168.")
                    || (s.starts_with("172.") && s.split('.').nth(1).and_then(|x| x.parse::<u8>().ok()).map(|x| (16..=31).contains(&x)).unwrap_or(false));
                if !private { return Some(std::net::IpAddr::V4(ip)); }
            }
            pos = rdata + rdlen;
        }
    }
    None
}
fn download_test(shared: &SharedState, use_proxy: bool) -> Value {
    let direct: Vec<&str> = vec![
        "https://mirrors.aliyun.com/ubuntu-releases/24.04/ubuntu-24.04.5.1-desktop-amd64.iso",
        "https://mirrors.cloud.tencent.com/ubuntu-releases/24.04/ubuntu-24.04.5.1-desktop-amd64.iso",
        "https://issuepcdn.baidupcs.com/issue/netdisk/yunguanjia/BaiduNetdisk_8.2.1.102.exe",
        "https://mirrors.aliyun.com/ubuntu-releases/24.04/ubuntu-24.04.4-desktop-amd64.iso",
        "https://mirrors.cloud.tencent.com/ubuntu-releases/24.04/ubuntu-24.04.4-desktop-amd64.iso",
        "https://dldir1.qq.com/qqfile/qq/PCQQ9.7.23/QQ9.7.23.29305.exe",
        "https://issuecdn.baidupcs.com/issue/netdisk/MACguanjia/BaiduNetdisk_mac_4.11.0.dmg"];
    let proxy_c: Vec<&str> = vec![
        "https://speed.cloudflare.com/__down?bytes=52428800",
        "https://cachefly.cachefly.net/100mb.test",
        "https://speed.hetzner.de/100MB.bin",
        "https://proof.ovh.net/files/100Mb.dat",
        "https://speedtest.tele2.net/100MB.zip"];
    let cands: Vec<String> = if use_proxy { proxy_c } else { direct }.iter().map(|s| s.to_string()).collect();
    let port = state_port(shared);
    let got = Arc::new(AtomicU64::new(0));
    let errors = Arc::new(Mutex::new(Vec::<String>::new()));
    let per_host = Arc::new(Mutex::new(HashMap::<String, u64>::new()));
    let deadline = Instant::now() + Duration::from_secs(if use_proxy { 15 } else { 12 });
    let start = Instant::now();
    let samples = Arc::new(Mutex::new(vec![(0.0f64, 0u64)]));
    let n_conn = if use_proxy { 6 } else { 8 };
    let mut handles = Vec::new();
    let mut spawn_err: Option<String> = None;
    for i in 0..n_conn {
        let (got, errors, per_host, cands) = (got.clone(), errors.clone(), per_host.clone(), cands.clone());
        let worker = move || {
            let mut order: Vec<String> = cands.iter().skip(i % cands.len()).chain(cands.iter().take(i % cands.len())).cloned().collect();
            let seg = i as u64;
            while let Some(url) = order.first().cloned() {
                if Instant::now() > deadline { return; }
                let host = url.split('/').nth(2).unwrap_or("").to_string();
                let mut builder = reqwest::blocking::Client::builder()
                    .user_agent("Mozilla/5.0")
                    .timeout(Duration::from_secs(6))
                    .redirect(reqwest::redirect::Policy::limited(5));
                if use_proxy {
                    if let Ok(px) = reqwest::Proxy::all(format!("http://127.0.0.1:{}", port)) { builder = builder.proxy(px); }
                } else {
                    builder = builder.no_proxy();
                    if let Some(ip) = dns_resolve_a(&host) {
                        builder = builder.resolve(&host, std::net::SocketAddr::new(ip, 443));
                    }
                }
                let client = match builder.build() { Ok(c) => c, Err(e) => { errors.lock().unwrap_or_else(|e| e.into_inner()).push(format!("{} {}", host, e)); order.remove(0); continue; } };
                let mut req = client.get(&url).header("Accept-Encoding", "identity");
                if !use_proxy {
                    req = req.header("Range", format!("bytes={}-{}", seg * 268435456, (seg + 1) * 268435456 - 1));
                }
                match req.send() {
                    Ok(mut resp) => {
                        if resp.status().as_u16() >= 400 {
                            errors.lock().unwrap_or_else(|e| e.into_inner()).push(format!("{} HTTP {}", host, resp.status().as_u16()));
                            order.remove(0); continue;
                        }
                        let mut buf = [0u8; 65536];
                        loop {
                            if Instant::now() > deadline { return; }
                            match resp.read(&mut buf) {
                                Ok(0) => break,
                                Ok(n) => {
                                    got.fetch_add(n as u64, Ordering::SeqCst);
                                    *per_host.lock().unwrap_or_else(|e| e.into_inner()).entry(host.clone()).or_insert(0) += n as u64;
                                }
                                Err(e) => { errors.lock().unwrap_or_else(|e| e.into_inner()).push(format!("{} {}", host, e)); break; }
                            }
                        }
                        return;
                    }
                    Err(e) => { errors.lock().unwrap_or_else(|e| e.into_inner()).push(format!("{} {}", host, e)); order.remove(0); }
                }
            }
        };
        match spawn_named_value(&format!("speedtest-{}", i), worker) {
            Ok(h) => handles.push(h),
            Err(e) => { spawn_err = Some(format!("测速线程创建失败（第 {} 个）：{}", i, e)); break; }
        }
    }
    // 采样峰值窗口（>=2 秒）
    while handles.iter().any(|h| !h.is_finished()) && Instant::now() < deadline + Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(250));
        samples.lock().unwrap_or_else(|e| e.into_inner()).push((start.elapsed().as_secs_f64(), got.load(Ordering::SeqCst)));
    }
    let mut panicked = 0usize;
    for h in handles { if h.join().is_err() { panicked += 1; } }
    if let Some(e) = spawn_err { errors.lock().unwrap_or_else(|e| e.into_inner()).push(e); }
    if panicked > 0 { errors.lock().unwrap_or_else(|e| e.into_inner()).push(format!("{} 个测速线程异常退出（panic），结果可能不完整", panicked)); }
    let total = got.load(Ordering::SeqCst);
    let secs = start.elapsed().as_secs_f64().max(0.1);
    let mut smp = samples.lock().unwrap_or_else(|e| e.into_inner()).clone();
    smp.push((secs, total));
    let mut peak = total as f64 / secs;
    for i in 0..smp.len() {
        for j in i + 1..smp.len() {
            let dt = smp[j].0 - smp[i].0;
            if dt < 2.0 { continue; }
            peak = peak.max((smp[j].1.saturating_sub(smp[i].1)) as f64 / dt);
            break;
        }
    }
    let ok = total > 256 * 1024;
    let mut errs = errors.lock().unwrap_or_else(|e| e.into_inner()).clone();
    errs.sort(); errs.dedup();
    let result = json!({"ok": ok, "err": if ok { String::new() } else if errs.is_empty() { "没下载到数据".into() } else { errs.join("；") },
      "mbps": peak * 8.0 / 1e6, "kbs": peak / 1024.0, "mbs": peak / 1e6,
      "avgMbs": total as f64 / secs / 1e6, "avgMbps": total as f64 * 8.0 / secs / 1e6});
    let hosts: Vec<String> = { let mut v: Vec<_> = per_host.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(h, b)| (h.clone(), *b)).collect();
        v.sort_by(|a, b| b.1.cmp(&a.1)); v.iter().map(|(h, b)| format!("{} {:.1}MB", h, *b as f64 / 1048576.0)).collect() };
    push_log(shared, &format!("测速{}：峰值 {:.1} MB/s（{:.0} Mbps），全程平均 {:.1} MB/s（{:.0} Mbps），共 {:.1}MB / {:.1}s，端点分布 {}{}",
        if use_proxy { "代理" } else { "公网直连" },
        result["mbs"].as_f64().unwrap_or(0.0), result["mbps"].as_f64().unwrap_or(0.0),
        result["avgMbs"].as_f64().unwrap_or(0.0), result["avgMbps"].as_f64().unwrap_or(0.0),
        total as f64 / 1048576.0, secs, if hosts.is_empty() { "无".into() } else { hosts.join("、") },
        if ok { String::new() } else { format!("，失败原因：{}", result["err"].as_str().unwrap_or("")) }));
    result
}

fn proxy_get(url: &str, port: u16, hops: u8) -> Result<String, String> {
    use std::net::TcpStream;
    let host = url.split('/').nth(2).unwrap_or("").to_string();
    let mut stream = TcpStream::connect_timeout(&format!("127.0.0.1:{}", port).parse().unwrap(), Duration::from_secs(8))
        .map_err(|e| if e.kind() == std::io::ErrorKind::ConnectionRefused { "ECONNREFUSED".to_string() } else { format!("查代理IP连不上：{}", e) })?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(8)));
    let req = format!("GET {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: VueClashMimoV1\r\nConnection: close\r\n\r\n", url, host);
    stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).map_err(|e| format!("查代理IP超时（当前节点可能连不通）：{}", e))?;
    let text = String::from_utf8_lossy(&raw).to_string();
    let status: u16 = text.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    if (300..400).contains(&status) {
        if hops >= 5 { return Err("查代理IP重定向太多次".into()); }
        let loc = text.lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            if k.eq_ignore_ascii_case("location") { Some(v.trim().to_string()) } else { None }
        }).ok_or("查代理IP重定向无地址")?;
        let next = if loc.starts_with("http") { loc } else { format!("http://{}{}", host, loc) };
        return proxy_get(&next, port, hops + 1);
    }
    if status != 200 { return Err(format!("HTTP {}", status)); }
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n");
    let body: &[u8] = match split { Some(i) => &raw[i + 4..], None => &[] };
    if text.to_lowercase().contains("transfer-encoding: chunked") {
        return Ok(String::from_utf8_lossy(&decode_chunked(body)).to_string());
    }
    Ok(String::from_utf8_lossy(body).to_string())
}
fn norm_country(c: &str) -> String {
    let map = [("US","United States"),("SG","Singapore"),("HK","Hong Kong"),("JP","Japan"),("TW","Taiwan"),("KR","Korea"),("GB","United Kingdom"),("UK","United Kingdom"),("DE","Germany"),("FR","France"),("CA","Canada"),("AU","Australia"),("NL","Netherlands"),("MY","Malaysia"),("TH","Thailand"),("VN","Vietnam"),("PH","Philippines"),("ID","Indonesia"),("IN","India"),("TR","Turkey"),("RU","Russia"),("CN","China")];
    let up = c.trim().to_uppercase();
    map.iter().find(|(k, _)| *k == up).map(|(_, v)| v.to_string()).unwrap_or_else(|| c.trim().to_string())
}
fn majority(vals: &[String]) -> String {
    let mut count: HashMap<&str, usize> = HashMap::new();
    for v in vals { if !v.is_empty() { *count.entry(v.as_str()).or_insert(0) += 1; } }
    count.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(a.0.len().cmp(&b.0.len())))
        .map(|(k, _)| k.to_string()).unwrap_or_default()
}
fn current_chain() -> Result<(String, String, String), String> {
    let p = core_api("GET", "/proxies", None)?;
    let proxies = p.get("proxies").cloned().unwrap_or(json!({}));
    let mut n = proxies.get("PROXY").and_then(|g| g.get("now")).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let group_now = n.clone();
    let mut chain: Vec<String> = Vec::new();
    for _ in 0..5 {
        if n.is_empty() { break; }
        chain.push(strip_sub_prefix(&n));
        match proxies.get(&n).and_then(|g| g.get("now")).and_then(|v| v.as_str()) {
            Some(next) if next != n => n = next.to_string(),
            _ => break,
        }
    }
    Ok((n, chain.join(" › "), group_now))
}
fn query_proxy_ip_once(port: u16) -> Result<Value, String> {
    let ts = now_ms();
    let urls = [
        format!("http://ip-api.com/json/?fields=status,message,query,country,regionName,city,timezone,isp,org,as,asname,hosting&_={}", ts),
        format!("http://ipinfo.io/json?_={}", ts),
        format!("http://api.ipify.org/?format=json&_={}", ts),
    ];
    let mut handles = Vec::new();
    let mut spawn_fail = String::new();
    for (i, url) in urls.into_iter().enumerate() {
        match spawn_named_value(&format!("proxy-ip-{}", i), move || -> Result<Value, String> {
            let text = proxy_get(&url, port, 0)?;
            let j: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
            let g = |k: &str| j.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let parsed = match i {
                0 => if g("status") == "success" { json!({"ip":g("query"),"country":norm_country(&g("country")),"region":g("regionName"),"city":g("city"),"timezone":g("timezone"),"isp":g("isp"),"org":g("org"),"asn":g("as"),"asname":g("asname"),"hosting":j.get("hosting").and_then(|v| v.as_bool()).unwrap_or(false)}) } else { Value::Null },
                1 => if !g("ip").is_empty() { json!({"ip":g("ip"),"country":norm_country(&g("country")),"region":g("region"),"city":g("city"),"timezone":g("timezone"),"isp":g("org"),"org":g("org"),"asn":"","asname":"","hosting":false}) } else { Value::Null },
                _ => if !g("ip").is_empty() { json!({"ip":g("ip"),"country":"","region":"","city":"","timezone":"","isp":"","org":"","asn":"","asname":"","hosting":false}) } else { Value::Null },
            };
            if parsed.is_null() { Err("查询站没返回".into()) } else { Ok(parsed) }
        }) {
            Ok(h) => handles.push(h),
            Err(e) => { if spawn_fail.is_empty() { spawn_fail = e; } }
        }
    }
    let mut results: Vec<Value> = Vec::new();
    let mut first_err = spawn_fail;
    for h in handles {
        match h.join() {
            Ok(Ok(v)) => {
                let ip = v.get("ip").and_then(|x| x.as_str()).unwrap_or("");
                if ip.split('.').count() == 4 && ip.split('.').all(|p| p.parse::<u8>().is_ok()) { results.push(v); }
            }
            Ok(Err(e)) => if first_err.is_empty() { first_err = e; },
            Err(_) => if first_err.is_empty() { first_err = "查代理IP线程 panic 退出".into(); },
        }
    }
    if results.is_empty() {
        return Err(if first_err.is_empty() { "查代理IP失败（没查到 IPv4 出口）".into() } else { first_err });
    }
    let ip = majority(&results.iter().map(|r| r.get("ip").and_then(|v| v.as_str()).unwrap_or("").to_string()).collect::<Vec<_>>());
    let same: Vec<Value> = results.into_iter().filter(|r| r.get("ip").and_then(|v| v.as_str()) == Some(ip.as_str())).collect();
    let pick = |k: &str| {
        let m = majority(&same.iter().map(|r| r.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string()).collect::<Vec<_>>());
        if !m.is_empty() { m } else { same.iter().find_map(|r| r.get(k).and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(|s| s.to_string())).unwrap_or_default() }
    };
    let (isp, org, asn) = (pick("isp"), pick("org"), pick("asn"));
    let isp_core = isp.to_lowercase().replace(", inc.", "").replace(" inc.", "").replace(", ltd.", "").replace(" ltd.", "").replace(", llc", "").trim().to_string();
    let provider = if !asn.is_empty() && !isp.is_empty() && !asn.to_lowercase().contains(&isp_core) {
        format!("{} · {}", asn, isp)
    } else if !asn.is_empty() { asn.clone() } else if !isp.is_empty() { isp.clone() } else { org.clone() };
    Ok(json!({"ip": ip, "country": pick("country"), "region": pick("region"), "city": pick("city"),
      "timezone": pick("timezone"), "isp": isp, "org": org, "asn": asn, "asname": pick("asname"),
      "provider": provider, "hosting": same.iter().any(|r| r.get("hosting").and_then(|v| v.as_bool()) == Some(true)),
      "sources": same.len()}))
}
fn proxy_info(shared: &SharedState) -> Result<Value, String> {
    if !core_running(shared) {
        // 启动竞态（真机 2026-12-22 12:02）：界面打开立刻查 IP，setup 的 ensure_core
        // 还在拉内核（root 常驻启动约 5 秒），旧写法直接报「内核未运行」吓用户。
        // 内核本就常驻：查 IP 先 ensure_core 等它起来（启动互斥保证不并发起第二个），
        // 拉起失败才把真实原因报出来，不再报竞态假失败。
        if let Err(e) = ensure_core(shared) {
            let e = format!("内核未运行且自动拉起失败：{}（详情看 error.log）", e);
            push_log(shared, &format!("level=error 查代理IP失败：{}", e));
            let bw = shared.lock_stats().last_proxy_speed.clone();
            return Ok(json!({"ok": false, "err": e, "bandwidth": bw}));
        }
    }
    // 查 IP 走系统代理同一个 mixed 端口：出口与系统代理实际流量完全一致（规则/全局=所选节点，直连=本地），
    // 不再经强制 PROXY 的专用口导致直连模式/规则例外下 IP 与系统代理实际出口不符
    let port = state_port(shared) as u16;
    let mut info: Option<Value> = None;
    let mut chain: Option<(String, String, String)> = None;
    let mut last_err = String::new();
    for _ in 0..2 {
        match current_chain() {
            Ok(before) => {
                let queried = match query_proxy_ip_once(port) {
                    Ok(v) => Ok(v),
                    Err(e) if e == "ECONNREFUSED" => {
                        // 专用入口没监听：重写配置热更新一次再查
                        let _ = reload_config_tx(shared);
                        std::thread::sleep(Duration::from_millis(600));
                        query_proxy_ip_once(port)
                    }
                    Err(e) => Err(e),
                };
                match queried {
                    Ok(v) => {
                        match current_chain() {
                            Ok(c) => {
                                if c.0 == before.0 { info = Some(v); chain = Some(c); break; }
                                info = None; // 查询期间节点变了，重查
                            }
                            Err(e) => { last_err = e; break; }
                        }
                    }
                    Err(e) => { last_err = e; break; }
                }
            }
            Err(e) => { last_err = e; break; }
        }
    }
    let (info, chain) = match (info, chain) {
        (Some(i), Some(c)) if i.get("ip").and_then(|v| v.as_str()).map(|s| !s.is_empty()).unwrap_or(false) => (i, c),
        _ => {
            let msg = if last_err.is_empty() { "查代理IP失败，请重试".to_string() } else { last_err };
            let quota = quota_blocked_recent(shared);
            let msg = if quota {
                format!("{}（订阅流量可能已用尽或已到期：请到订阅站查看剩余流量/续费）", msg)
            } else { msg };
            if quota {
                push_log(shared, &format!("level=error 查代理IP失败：{}（已暂停自动换节点）", msg));
            } else {
                push_log(shared, &format!("level=error 查代理IP失败：{}（已触发自动换节点，30 秒冷却）", msg));
            }
            // 查 IP 三站全失败 = 当前节点真流量不通，主动换节点，
            // 不等 root 内核日志尾随、更不能一直 502 到用户手动换
            trigger_node_switch(shared);
            return Err(msg);
        }
    };
    let delay = core_api("GET", &format!("/group/{}/delay?url={}&timeout=5000", url_encode(&chain.2), url_encode("https://www.gstatic.com/generate_204")), None)
        .ok().and_then(|d| d.get(&chain.0).and_then(|v| v.as_u64())).unwrap_or(0);
    push_log(shared, &format!("代理IP 经 {} -> {} {}（{}站一致）", chain.1,
        info.get("ip").and_then(|v| v.as_str()).unwrap_or(""),
        [info.get("city").and_then(|v| v.as_str()).unwrap_or(""), info.get("country").and_then(|v| v.as_str()).unwrap_or("")]
            .iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(", "),
        info.get("sources").and_then(|v| v.as_u64()).unwrap_or(0)));
    let bw = shared.lock_stats().last_proxy_speed.clone();
    let mut out = info.as_object().cloned().unwrap_or_default();
    out.insert("ok".into(), json!(true));
    out.insert("node".into(), json!(chain.0));
    out.insert("via".into(), json!(chain.1));
    out.insert("delay".into(), json!(delay));
    out.insert("bandwidth".into(), bw.unwrap_or(Value::Null));
    Ok(Value::Object(out))
}

// ---- 硬件信息（macOS system_profiler）----
fn phy_label(phy: &str) -> String {
    let lower = phy.to_lowercase();
    let gen = if lower.contains("802.11be") { "Wi-Fi 7" } else if lower.contains("802.11ax") { "Wi-Fi 6" }
        else if lower.contains("802.11ac") { "Wi-Fi 5" } else if lower.contains("802.11n") { "Wi-Fi 4" } else { "" };
    if phy.is_empty() { String::new() } else if gen.is_empty() { phy.to_string() } else { format!("{}（{}）", phy, gen) }
}
fn find_wifi(obj: &Value) -> Option<(Value, Value)> {
    match obj {
        Value::Object(o) => {
            if let Some(cur) = o.get("spairport_current_network_information") {
                return Some((obj.clone(), cur.clone()));
            }
            for v in o.values() { if let Some(r) = find_wifi(v) { return Some(r); } }
            None
        }
        Value::Array(a) => { for v in a { if let Some(r) = find_wifi(v) { return Some(r); } } None }
        _ => None,
    }
}
fn parse_wifi(obj: &Value) -> Value {
    let (iface, cur) = match find_wifi(obj) { Some(x) => x, None => return json!({"ok": false, "err": "Wi-Fi 未连接（可能在用网线）"}) };
    let g = |o: &Value, k: &str| o.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let ch = g(&cur, "spairport_network_channel");
    // "40 (5GHz, 80MHz)"
    let (mut channel, mut band, mut width) = (String::new(), String::new(), String::new());
    if let Some((num, rest)) = ch.split_once('(') {
        channel = num.trim().to_string();
        let rest = rest.trim_end_matches(')');
        let mut parts = rest.split(',');
        band = parts.next().unwrap_or("").trim().replace("2GHz", "2.4GHz");
        width = parts.next().unwrap_or("").trim().to_string();
    }
    let sig_str = g(&cur, "spairport_signal_noise");
    let nums: Vec<i64> = sig_str.split(|c: char| !(c.is_ascii_digit() || c == '-'))
        .filter(|s| !s.is_empty() && *s != "-").filter_map(|s| s.parse().ok()).collect();
    let modes = { let m = g(&iface, "spairport_supported_phymodes"); if m.is_empty() { g(&iface, "spairport_caps") } else { m } };
    let phy = g(&cur, "spairport_network_phymode");
    json!({"ok": true, "ssid": g(&cur, "_name"), "iface": g(&iface, "_name"), "channel": channel,
      "band": band, "width": width,
      "signal": nums.first().copied(), "noise": nums.get(1).copied(),
      "rate": cur.get("spairport_network_rate").and_then(|v| v.as_f64()).unwrap_or(0.0),
      "phy": phy, "phyLabel": phy_label(&phy),
      "card": g(&iface, "spairport_wireless_card_type"), "modes": modes,
      "support7": modes.contains("802.11be") || phy.contains("802.11be"),
      "security": g(&cur, "spairport_security_mode"),
      "country": ({ let c = g(&iface, "spairport_wireless_country_code"); if c.is_empty() { g(&cur, "spairport_network_country_code") } else { c } })})
}
fn collect_objects(obj: &Value, pred: &dyn Fn(&Map<String, Value>) -> bool, out: &mut Vec<Value>) {
    match obj {
        Value::Object(o) => {
            if pred(o) { out.push(obj.clone()); }
            for v in o.values() { collect_objects(v, pred, out); }
        }
        Value::Array(a) => for v in a { collect_objects(v, pred, out); },
        _ => {}
    }
}
fn parse_ethernet(eth: &Value, net: &Value) -> Vec<Value> {
    let mut nets: HashMap<String, Value> = HashMap::new();
    let mut found = Vec::new();
    collect_objects(net, &|o| o.contains_key("interface") && (o.contains_key("hardware") || o.contains_key("MAC")), &mut found);
    for n in found {
        if let Some(dev) = n.get("interface").and_then(|v| v.as_str()) {
            nets.insert(dev.to_string(), json!({"name": n.get("_name").cloned().unwrap_or(json!("")),
              "hardware": n.get("hardware").cloned().unwrap_or(json!("")),
              "mac": n.get("MAC").cloned().unwrap_or(json!("")),
              "ip": n.get("ip").and_then(|v| if v.is_array() { v.get(0).cloned() } else { Some(v.clone()) }).unwrap_or(json!(""))}));
        }
    }
    let mut found = Vec::new();
    collect_objects(eth, &|o| o.contains_key("spethernet_BSD_Device_Name") || o.contains_key("spethernet_Product"), &mut found);
    let g = |o: &Value, k: &str| o.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let mut list: Vec<Value> = Vec::new();
    for o in found {
        let dev = g(&o, "spethernet_BSD_Device_Name");
        if dev.is_empty() || list.iter().any(|x: &Value| x.get("dev").and_then(|v| v.as_str()) == Some(dev.as_str())) { continue; }
        let net_info = nets.get(&dev).cloned().unwrap_or(json!({}));
        list.push(json!({"dev": dev,
          "name": ({ let n = g(&o, "_name"); if n.is_empty() { net_info.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string() } else { n } }),
          "vendor": g(&o, "spethernet_Vendor"), "product": g(&o, "spethernet_Product"),
          "driver": ({ let d = g(&o, "spethernet_Driver"); if d.is_empty() { g(&o, "spethernet_Driver_Version") } else { d } }),
          "subtype": g(&o, "spethernet_MediaSubtype"), "options": g(&o, "spethernet_MediaOptions"),
          "mac": ({ let m = g(&o, "spethernet_MAC_Address"); if m.is_empty() { net_info.get("mac").and_then(|v| v.as_str()).unwrap_or("").to_string() } else { m } }),
          "ip": net_info.get("ip").cloned().unwrap_or(json!(""))}));
    }
    if list.is_empty() {
        for (dev, n) in &nets {
            let hw = n.get("hardware").and_then(|v| v.as_str()).unwrap_or("");
            let name = n.get("name").and_then(|v| v.as_str()).unwrap_or("");
            if hw.to_lowercase().contains("ethernet") || name.contains("有线") || name.to_lowercase().contains("ethernet") {
                list.push(json!({"dev": dev, "name": name, "vendor": "", "product": "", "driver": "",
                  "subtype": "", "options": "", "mac": n.get("mac").cloned().unwrap_or(json!("")),
                  "ip": n.get("ip").cloned().unwrap_or(json!(""))}));
            }
        }
    }
    list.sort_by_key(|x| {
        let s = format!("{}{}{}", x.get("subtype").and_then(|v| v.as_str()).unwrap_or(""),
            x.get("product").and_then(|v| v.as_str()).unwrap_or(""),
            x.get("options").and_then(|v| v.as_str()).unwrap_or(""));
        let name = x.get("name").and_then(|v| v.as_str()).unwrap_or("");
        -((if s.contains("2500") || s.contains("2.5") { 2 } else { 0 })
            + if name.to_lowercase().contains("ethernet") || name.contains("有线") { 1 } else { 0 })
    });
    list
}
fn parse_traffic(shared: &SharedState, text: &str) -> HashMap<String, Value> {
    let mut raw: HashMap<String, (u64, u64)> = HashMap::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 10 || !f[0].starts_with("en") || !f[0][2..].chars().all(|c| c.is_ascii_digit()) { continue; }
        let (down, up) = (f[6].parse::<u64>().unwrap_or(0), f[9].parse::<u64>().unwrap_or(0));
        let e = raw.entry(f[0].to_string()).or_insert((0, 0));
        if down + up > e.0 + e.1 { *e = (down, up); }
    }
    let now = now_ms();
    let mut out = HashMap::new();
    let mut sh = lock_bg(&shared);
    for (dev, (down, up)) in raw {
        let (dr, ur) = match sh.stats.traffic_prev.get(&dev) {
            Some((pd, pu, pt)) if now > *pt => {
                let dt = (now - pt) as f64 / 1000.0;
                (down.saturating_sub(*pd) as f64 / dt, up.saturating_sub(*pu) as f64 / dt)
            }
            _ => (0.0, 0.0),
        };
        sh.stats.traffic_prev.insert(dev.clone(), (down, up, now));
        out.insert(dev, json!({"downTotal": down, "upTotal": up, "downRate": dr, "upRate": ur}));
    }
    out
}
fn network_info(shared: &SharedState, force: bool) -> Value {
    if !cfg!(target_os = "macos") {
        return json!({"wifi": {"ok": false, "err": "仅 macOS 显示硬件信息"}, "ethernet": []});
    }
    let base = {
        let sh = lock_bg(&shared);
        match &sh.ui.net_cache {
            Some((t, v)) if !force && now_ms() - t <= 15000 => Some(v.clone()),
            _ => None,
        }
    };
    let base = match base {
        Some(b) => b,
        None => {
            let air = run_cmd_timeout("/usr/sbin/system_profiler", &["SPAirPortDataType", "-json"], 15)
                .unwrap_or_else(|e| { push_log(shared, &format!("level=warning Wi-Fi 硬件信息读取失败：{}", e)); String::new() });
            let eth = run_cmd_timeout("/usr/sbin/system_profiler", &["SPEthernetDataType", "-json"], 15)
                .unwrap_or_else(|e| { push_log(shared, &format!("level=warning 有线网卡信息读取失败：{}", e)); String::new() });
            let net = run_cmd_timeout("/usr/sbin/system_profiler", &["SPNetworkDataType", "-json"], 15)
                .unwrap_or_else(|e| { push_log(shared, &format!("level=warning 网络信息读取失败：{}", e)); String::new() });
            let wifi = serde_json::from_str::<Value>(&air).map(|v| parse_wifi(&v))
                .unwrap_or_else(|e| json!({"ok": false, "err": format!("读取 Wi-Fi 失败：{}", e)}));
            let ethernet = parse_ethernet(
                &serde_json::from_str(&eth).unwrap_or(json!({})),
                &serde_json::from_str(&net).unwrap_or(json!({})));
            let b = json!({"wifi": wifi, "ethernet": ethernet});
            shared.lock_ui().net_cache = Some((now_ms(), b.clone()));
            b
        }
    };
    let traffic_text = run_cmd_timeout("/usr/sbin/netstat", &["-ibn"], 5)
        .unwrap_or_else(|e| { push_log(shared, &format!("level=warning 网卡流量读取失败：{}", e)); String::new() });
    let traffic = parse_traffic(shared, &traffic_text);
    let ifconfig_ip = |dev: &str| -> (String, String, bool) {
        let out = run_cmd_timeout("/sbin/ifconfig", &[dev], 5)
            .unwrap_or_else(|e| { push_log(shared, &format!("level=warning 网卡 {} 状态读取失败：{}", dev, e)); String::new() });
        let media = out.lines().find_map(|l| l.trim().strip_prefix("media:")).map(|s| s.trim().to_string()).unwrap_or_default();
        let ip = out.lines().find_map(|l| {
            let t = l.trim();
            t.strip_prefix("inet ").and_then(|r| r.split_whitespace().next()).map(|s| s.to_string())
        }).unwrap_or_default();
        (media, ip, out.contains("status: active"))
    };
    let mut eth_out: Vec<Value> = Vec::new();
    for e in base.get("ethernet").and_then(|v| v.as_array()).cloned().unwrap_or_default() {
        let dev = e.get("dev").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let (media, ip, active) = ifconfig_ip(&dev);
        let mut o = e.as_object().cloned().unwrap_or_default();
        o.insert("media".into(), json!(media));
        o.insert("active".into(), json!(active));
        if !ip.is_empty() { o.insert("ip".into(), json!(ip)); }
        o.insert("traffic".into(), traffic.get(&dev).cloned().unwrap_or(Value::Null));
        eth_out.push(Value::Object(o));
    }
    let mut wifi = base.get("wifi").cloned().unwrap_or(json!({}));
    let iface = wifi.get("iface").and_then(|v| v.as_str()).unwrap_or("").to_string();
    if let Some(o) = wifi.as_object_mut() {
        let ip = if iface.is_empty() { String::new() } else { ifconfig_ip(&iface).1 };
        o.insert("ip".into(), json!(ip));
        o.insert("traffic".into(), traffic.get(&iface).cloned().unwrap_or(Value::Null));
    }
    json!({"wifi": wifi, "ethernet": eth_out})
}


#[cfg(test)]
mod subscription_url_tests {
    use super::*;
    #[test]
    fn public_ip_classification() {
        for ip in ["8.8.8.8", "1.1.1.1", "223.5.5.5", "2606:4700:4700::1111"] {
            assert!(is_public_ip(ip.parse().unwrap()), "{}", ip);
        }
        for ip in ["127.0.0.1", "10.0.0.1", "172.16.0.1", "192.168.1.1", "169.254.1.1",
                   "100.64.0.1", "198.20.0.1", "0.0.0.0", "224.0.0.1", "::1", "fe80::1",
                   "fd00::1", "::ffff:127.0.0.1", "2001:db8::1"] {
            assert!(!is_public_ip(ip.parse().unwrap()), "{}", ip);
        }
    }
    #[test]
    fn subscription_url_rejects_http_and_internal() {
        // 不触发真实 DNS：以下都在解析前或 IP 字面量阶段被拒
        assert!(validate_subscription_url("http://example.com/sub?token=x").is_err());
        assert!(validate_subscription_url("https://localhost/sub").is_err());
        assert!(validate_subscription_url("https://a.localhost/sub").is_err());
        assert!(validate_subscription_url("https://127.0.0.1/sub").is_err());
        assert!(validate_subscription_url("https://192.168.1.1/sub").is_err());
        assert!(validate_subscription_url("https://169.254.169.254/latest/meta-data").is_err());
        assert!(validate_subscription_url("https://[::1]/sub").is_err());
        assert!(validate_subscription_url("https://user:pass@8.8.8.8/sub").is_err());
        assert!(validate_subscription_url("https://8.8.8.8/sub?token=x").is_ok());
        // 错误信息不带 token/完整 URL
        let err = validate_subscription_url("http://example.com/sub?token=SECRETTOKEN").unwrap_err();
        assert!(!err.contains("SECRETTOKEN"), "{}", err);
    }
}
