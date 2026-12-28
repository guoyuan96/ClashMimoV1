// ---- P2-001/002/003/004/005：链路诊断、节点健康分层、globalScript 诚实能力声明、特权助手完整性、脱敏诊断包 ----
// 口径（docs/engineering/09_MASTER_REMEDIATION_BACKLOG.md P2）：只报告本机可实测的分层结果，不承诺第三方 CDN；
// `globalScript` 当前 mihomo 不执行（只保存文本），任何输出不得宣称其生效；
// 诊断包导出前必须脱敏：订阅 raw/URL、文本中的 URL 路径与查询参数、Bearer/secret/token/password 值、邮箱一律替换。

/// 脱敏文本：URL 只保留 scheme://host，路径/查询参数替换；Bearer、secret/token/password 等赋值、邮箱替换为占位符。
fn redact_sensitive_text(input: &str) -> String {
    // 1) URL：保留 scheme://host，其余替换为 /<redacted>
    let mut rebuilt = String::with_capacity(input.len());
    let mut rest: &str = input;
    loop {
        let next = ["https://", "http://", "socks5://", "socks://", "wss://", "ws://"]
            .iter().filter_map(|s| rest.find(s).map(|i| (i, *s))).min_by_key(|(i, _)| *i);
        let Some((idx, scheme)) = next else { rebuilt.push_str(rest); break; };
        rebuilt.push_str(&rest[..idx]);
        let after = &rest[idx + scheme.len()..];
        let end = after.find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')' | '(' | ']' | '}' | '，' | '。' | '；'))
            .unwrap_or(after.len());
        let tail = &after[..end];
        let host_end = tail.find(|c| matches!(c, '/' | '?' | '#')).unwrap_or(tail.len());
        let raw_host = &tail[..host_end];
        // URL 里的 user:pass@ 凭据一律不保留，只留纯主机名
        let host = raw_host.rsplit('@').next().unwrap_or(raw_host);
        if host.is_empty() {
            rebuilt.push_str(scheme);
        } else {
            rebuilt.push_str(scheme);
            rebuilt.push_str(host);
            if host_end < tail.len() { rebuilt.push_str("/<redacted>"); }
        }
        rest = &after[end..];
    }
    let mut out = rebuilt;
    // 2) Bearer <token>
    out = redact_after_marker(&out, "Bearer ", "<redacted>");
    // 3) key=value / key: value 形式（不区分大小写）
    for key in ["secret", "token", "password", "passwd", "authorization", "api_key", "apikey", "access_token", "refresh_token"] {
        out = redact_kv(&out, key);
    }
    // 4) 邮箱地址
    redact_emails(&out)
}
fn redact_after_marker(text: &str, marker: &str, replacement: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let m = marker.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while let Some(rel) = lower[i..].find(&m) {
        let start = i + rel;
        let after = start + m.len();
        out.push_str(&text[i..after]);
        let tail = &text[after..];
        let end = tail.find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';' | '}' | ')' | ']' | '<')).unwrap_or(tail.len());
        if end == tail.len() || end > 0 {
            if end > 0 { out.push_str(replacement); }
        }
        i = after + end;
    }
    out.push_str(&text[i..]);
    out
}
fn redact_kv(text: &str, key: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while let Some(rel) = lower[i..].find(key) {
        let start = i + rel;
        let prev_ok = start == 0
            || !(lower.as_bytes()[start - 1].is_ascii_alphanumeric() || lower.as_bytes()[start - 1] == b'_');
        let key_end = start + key.len();
        let rest_l = &lower[key_end..];
        let ws = rest_l.len() - rest_l.trim_start().len();
        let sep = rest_l[ws..].chars().next();
        if prev_ok && matches!(sep, Some('=') | Some(':')) {
            let mut p = key_end + ws + 1;
            while p < text.len() && matches!(text.as_bytes()[p], b' ' | b'\t' | b'"' | b'\'') { p += 1; }
            let mut q = p;
            while q < text.len() {
                let c = text.as_bytes()[q];
                if c.is_ascii_whitespace() || matches!(c, b',' | b';' | b'}' | b')' | b']' | b'"' | b'\'' | b'&') { break; }
                q += 1;
            }
            if q > p {
                out.push_str(&text[i..p]);
                out.push_str("<redacted>");
                i = q;
                continue;
            }
        }
        out.push_str(&text[i..key_end]);
        i = key_end;
    }
    out.push_str(&text[i..]);
    out
}
fn redact_emails(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'@' {
            let mut l = i;
            while l > 0 {
                let c = bytes[l - 1];
                if c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'%' | b'+' | b'-') { l -= 1; } else { break; }
            }
            let mut r = i + 1;
            while r < bytes.len() {
                let c = bytes[r];
                if c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-') { r += 1; } else { break; }
            }
            if l < i && r > i + 1 && bytes[i + 1..r].contains(&b'.') {
                let written = i - l; // 本地部分全是 ASCII，字节数=字符数
                let keep = out.len().saturating_sub(written);
                out.truncate(keep);
                out.push_str("<email>");
                i = r;
                continue;
            }
        }
        let ch = text[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn tail_redacted_file(path: &Path, max_bytes: u64, max_lines: usize) -> Value {
    let meta = match std::fs::metadata(path) {
        Ok(m) if m.is_file() => m,
        _ => return json!({"exists": false, "truncated": false, "lines": []}),
    };
    let size = meta.len();
    let truncated = size > max_bytes;
    let mut buf = Vec::new();
    if let Ok(mut f) = std::fs::File::open(path) {
        use std::io::{Read, Seek, SeekFrom};
        if truncated { let _ = f.seek(SeekFrom::Start(size - max_bytes)); }
        let _ = f.take(max_bytes).read_to_end(&mut buf);
    }
    let text = String::from_utf8_lossy(&buf);
    let mut lines: Vec<String> = text.lines().map(|l| redact_sensitive_text(l).chars().take(1000).collect()).collect();
    if lines.len() > max_lines { lines = lines.split_off(lines.len() - max_lines); }
    json!({"exists": true, "size": size, "truncated": truncated, "lines": lines})
}

/// 诊断用 state 摘要：订阅脱敏（丢弃 raw/url），自定义规则/脚本/覆写只保留数量，不导出原文。
fn sanitize_diagnostics_state(state: &Value) -> Value {
    let subs_list: Vec<Value> = subs(state).iter().map(|s| {
        let mut o = sanitize_sub(s);
        if let Some(m) = o.as_object_mut() { m.remove("url"); m.remove("urlEnc"); m.remove("raw"); }
        o
    }).collect();
    let len_of = |k: &str| state.get(k).and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
    let chars_of = |k: &str| state.get(k).and_then(|v| v.as_str()).map(|s| s.chars().count()).unwrap_or(0);
    json!({
        "port": state.get("port"), "mode": state.get("mode"), "tun": state.get("tun"),
        "autostart": state.get("autostart"), "allowLan": state.get("allowLan"),
        "logLevel": state.get("logLevel"), "ipv6": state.get("ipv6"),
        "dnsOverrideSet": state.get("dnsOverride").and_then(|v| v.as_str()).map(|s| !s.is_empty()).unwrap_or(false),
        "selectionSource": state.get("selectionSource"), "stateRevision": state_revision_of(state),
        "currentSubId": state.get("currentSubId"), "selectedGroup": state.get("selectedGroup"),
        "subscriptions": subs_list,
        "counts": {
            "customRules": len_of("customRules"), "disabledRules": len_of("disabledRules"),
            "forcedProxyApps": len_of("forcedProxyApps"),
            "globalScriptChars": chars_of("globalScript"), "globalMergeChars": chars_of("globalMerge"),
            "kernelConfigOverrideKeys": state.get("kernelConfigOverride").and_then(|v| v.as_object()).map(|o| o.len()).unwrap_or(0),
        },
    })
}

#[cfg(unix)]
fn file_security_report(path: &Path) -> Value {
    use std::os::unix::fs::MetadataExt;
    match std::fs::symlink_metadata(path) {
        Ok(m) => {
            let mode = m.mode() & 0o777;
            json!({
                "exists": true, "isSymlink": m.file_type().is_symlink(), "isFile": m.is_file(),
                "uid": m.uid(), "rootOwned": m.uid() == 0, "mode": format!("{:o}", mode),
                "groupOrOtherWritable": mode & 0o022 != 0, "worldWritable": mode & 0o002 != 0, "size": m.len(),
            })
        }
        Err(_) => json!({"exists": false}),
    }
}
#[cfg(not(unix))]
fn file_security_report(path: &Path) -> Value {
    match std::fs::symlink_metadata(path) {
        Ok(m) => json!({"exists": true, "isSymlink": m.file_type().is_symlink(), "isFile": m.is_file(), "size": m.len()}),
        Err(_) => json!({"exists": false}),
    }
}

/// 校验 sudoers 规则是否是最小权限：
/// - `Defaults!<helper> ...` 行只允许本助手作用域内的 env_reset、!setenv、secure_path（v5 安装脚本写入的环境收紧行）；
/// - 其他有效行只允许 NOPASSWD 后恰好 3 个精确命令（helper start/stop/status），不许通配符、通配路径或附加命令。
fn sudoers_rule_ok(content: &str, helper_path: &str) -> bool {
    let mut found = false;
    let helper_scope = format!("!{}", helper_path);
    for line in content.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        if let Some(rest) = line.strip_prefix("Defaults") {
            // 只认绑定到本助手的 Defaults!<helper>；全局 Defaults / Defaults!ALL 等一律判不安全
            let Some(scoped) = rest.strip_prefix(&helper_scope) else { return false; };
            // 防止 Defaults!<helper>xxx 之类前缀匹配
            if !scoped.is_empty() && !scoped.starts_with(char::is_whitespace) { return false; }
            let opts: Vec<&str> = scoped.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
            if opts.is_empty() { return false; }
            for opt in opts {
                let path_ok = opt.strip_prefix("secure_path=")
                    .map(|p| p.trim_matches('"') == "/usr/bin:/bin:/usr/sbin:/sbin").unwrap_or(false);
                if opt != "env_reset" && opt != "!setenv" && !path_ok { return false; }
            }
            continue;
        }
        let Some((_, cmds)) = line.split_once("NOPASSWD:") else { return false; };
        let parts: Vec<&str> = cmds.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
        let expect = [format!("{} start", helper_path), format!("{} stop", helper_path), format!("{} status", helper_path)];
        if parts.len() != expect.len() || expect.iter().zip(parts.iter()).any(|(w, p)| w != p) { return false; }
        let who = line.split_whitespace().next().unwrap_or("");
        if who.is_empty() || who.contains('#') || who.contains(',') { return false; }
        found = true;
    }
    found
}

/// 纯判定：由文件安全报告（exists/isFile/isSymlink/rootOwned/*Writable）、助手版本、内核哈希一致性与
/// sudoers 最小权限得出 installed/clean/secure/upgrade 原因（单测可直接覆盖）。
/// 注意字段语义：exists/rootOwned/isFile 为 true 是好，*Writable/isSymlink 为 true 是坏。
fn helper_integrity_flags(helper_file: &Value, kernel_file: &Value, version: Option<u8>,
    kernel_hash_match: bool, sudoers_ok: bool) -> (bool, bool, bool, bool, bool, Vec<&'static str>) {
    let b = |v: &Value, k: &str| v.get(k).and_then(|x| x.as_bool()).unwrap_or(false);
    let clean = |v: &Value| b(v, "isFile") && !b(v, "isSymlink");
    let secure = |v: &Value| b(v, "rootOwned") && !b(v, "groupOrOtherWritable") && !b(v, "worldWritable");
    let installed = b(helper_file, "exists");
    let helper_clean = clean(helper_file);
    let kernel_clean = clean(kernel_file);
    let helper_secure = secure(helper_file);
    let kernel_secure = secure(kernel_file);
    let mut reasons: Vec<&'static str> = Vec::new();
    if installed {
        if version.is_none() { reasons.push("无法通过当前 sudoers 读取助手状态/版本（可能是旧版 v1 或 sudoers 非最小权限）"); }
        else if version != Some(5) { reasons.push("助手版本不是 v5"); }
        if !kernel_hash_match { reasons.push("root 内核副本与应用内核 SHA-256 不一致"); }
        if !helper_clean || !kernel_clean || !helper_secure || !kernel_secure { reasons.push("助手/内核文件属主、权限或类型异常"); }
        if !sudoers_ok { reasons.push("sudoers 规则不是最小权限（应为 start/stop/status 三条命令）"); }
    }
    (installed, helper_clean, kernel_clean, helper_secure, kernel_secure, reasons)
}

/// P2-004：特权助手/内核副本/sudoers 的权限、属主、版本与 SHA-256 绑定报告。只读，不修改系统。
fn helper_integrity_report(shared: &SharedState) -> Value {
    let app = { shared.lock_ui().app.clone() };
    let bin = core_bin(&app);
    let (hash_ok, hash_out) = run_cmd("/usr/bin/shasum", &["-a", "256", &bin.to_string_lossy()]);
    let app_hash = hash_out.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
    let app_hash_ok = hash_ok && app_hash.len() == 64 && app_hash.bytes().all(|b| b.is_ascii_hexdigit());
    let status = tun_helper_status();
    let version = status.as_ref().map(|(v, _)| *v);
    let installed_hash = status.as_ref().map(|(_, h)| h.clone()).unwrap_or_default();
    let helper_file = file_security_report(Path::new(TUN_HELPER_PATH));
    let kernel_file = file_security_report(Path::new(TUN_HELPER_KERNEL));
    let sudoers_path = "/etc/sudoers.d/vueclashmimo-gptv1";
    let sudoers_file = file_security_report(Path::new(sudoers_path));
    // /etc/sudoers.d 文件权限是 0440 root:wheel，普通管理员不在 wheel 组时读不了（2026-12-29 真机实证:
    // cat 报 Permission denied）。旧写法 unwrap_or_default 把读失败当空内容 → sudoers_rule_ok=false →
    // 真机合法 v5 安装也永远报 upgradeRequired。读得到就严格校验内容；读不到则以 `sudo -n helper status`
    // 免密可用（version 可读出）作为 sudoers 已放行该助手的可用性依据，并在报告中明确标注未直读校验。
    let (sudoers_readable, sudoers_ok) = match std::fs::read_to_string(sudoers_path) {
        Ok(text) => (true, sudoers_rule_ok(&text, TUN_HELPER_PATH)),
        Err(_) => (false, version == Some(5)),
    };
    let kernel_hash_match = app_hash_ok && !installed_hash.is_empty() && installed_hash.eq_ignore_ascii_case(&app_hash);
    let (installed, helper_clean, kernel_clean, helper_secure, kernel_secure, reasons) =
        helper_integrity_flags(&helper_file, &kernel_file, version, kernel_hash_match, sudoers_ok);
    let _ = (helper_clean, kernel_clean);
    let upgrade_required = installed && !reasons.is_empty();
    let mut summary = if !installed {
        "未安装 TUN 特权助手（开启 TUN 时首次安装，会校验 v5 与内核 SHA-256）".to_string()
    } else if upgrade_required {
        format!("TUN 特权助手需要校验/升级：{}", reasons.join("；"))
    } else if !sudoers_readable {
        format!("TUN 特权助手 v5 正常：sudo 免密 status 可用（sudoers 文件 0440 root:wheel 当前用户不可读，未直读校验内容），root 内核副本 SHA-256 与应用内核一致（{}…）", &app_hash[..12.min(app_hash.len())])
    } else {
        format!("TUN 特权助手 v5 正常：sudoers 最小权限，root 内核副本 SHA-256 与应用内核一致（{}…）", &app_hash[..12.min(app_hash.len())])
    };
    if installed && !upgrade_required && !sudoers_readable && !summary.contains("未直读校验") {
        summary.push_str("（sudoers 文件当前用户不可读，未直读校验内容）");
    }
    json!({
        "installed": installed, "version": version, "upgradeRequired": upgrade_required,
        "appKernelPath": bin.to_string_lossy(), "appKernelSha256": if app_hash_ok { app_hash.clone() } else { String::new() },
        "installedKernelSha256": installed_hash, "kernelHashMatch": kernel_hash_match,
        "helperFile": helper_file, "kernelFile": kernel_file, "sudoersFile": sudoers_file,
        "sudoersRuleOk": sudoers_ok, "sudoersFileReadable": sudoers_readable,
        "helperSecure": helper_secure, "kernelSecure": kernel_secure,
        "summary": summary,
    })
}

/// P2-003：globalScript 能力声明。mihomo 没有 Clash 旧版 JS 脚本引擎，保存的文本不会被执行。
fn global_script_capability() -> Value {
    json!({
        "supported": false,
        "applied": false,
        "detail": "当前 mihomo 内核不执行 Clash 旧版 globalScript（无 JS 脚本引擎）；文本仅保存在 state 中，不写入配置、不生效，界面不得宣称已启用",
    })
}

fn node_configured_in_state(state: &Value, name: &str) -> bool {
    let want = strip_sub_prefix(name);
    for sub in subs(state) {
        let Some(doc) = parse_subscription(&sub) else { continue; };
        let sub_name = sub.get("name").and_then(|v| v.as_str()).unwrap_or("");
        if let Some(list) = doc.get("proxies").and_then(|v| v.as_array()) {
            for p in list {
                let Some(pn) = p.get("name").and_then(|v| v.as_str()) else { continue; };
                if pn == name || strip_sub_prefix(pn) == want || format!("[{}] {}", sub_name, pn) == name { return true; }
            }
        }
    }
    false
}

/// P2-002：节点健康分层（configured → reachable → proxy_https → exit_ip → throughput）。
/// 只对当前实际使用的节点实测代理 HTTPS/出口 IP；非当前节点如实标 unverified，不切换节点制造假结论。
fn node_health(shared: &SharedState, arg: &Value) -> Result<Value, String> {
    let name = crate::ipc::string_arg(arg).trim().to_string();
    if name.is_empty() { return Err("node-health 需要节点名（字符串或 {name}）".into()); }
    if name.chars().count() > 200 { return Err("节点名过长（最多 200 字）".into()); }
    let state = { let sh = lock_bg(shared); sh.state.clone() };
    let mut layers: Vec<Value> = Vec::new();
    let configured = node_configured_in_state(&state, &name);
    layers.push(json!({"layer": "configured", "label": "配置有效", "status": if configured { "ok" } else { "failed" },
        "detail": if configured { "订阅配置中存在该节点" } else { "当前订阅 YAML 里找不到该节点（可能订阅已更新/删除，需刷新节点页）" }}));
    let running = core_running(shared);
    let mut leaf = String::new();
    let mut is_current = false;
    if !running {
        layers.push(json!({"layer": "reachable", "label": "节点可连接", "status": "unknown", "detail": "内核未运行，无法探测"}));
        layers.push(json!({"layer": "proxy_https", "label": "代理 HTTPS", "status": "unknown", "detail": "内核未运行"}));
        layers.push(json!({"layer": "exit_ip", "label": "出口 IP", "status": "unknown", "detail": "内核未运行"}));
    } else {
        match delay_one_result(&name, 5000) {
            Ok(0) => layers.push(json!({"layer": "reachable", "label": "节点可连接", "status": "failed", "detail": "mihomo 延迟探测返回 Timeout（节点连不通）"})),
            Ok(ms) => layers.push(json!({"layer": "reachable", "label": "节点可连接", "status": "ok", "delayMs": ms, "detail": format!("mihomo 延迟探测 {}ms", ms)})),
            Err(e) => layers.push(json!({"layer": "reachable", "label": "节点可连接", "status": "failed", "detail": e})),
        }
        if let Ok((current, _, _)) = current_chain() {
            leaf = strip_sub_prefix(&current);
            is_current = !leaf.is_empty() && (leaf == strip_sub_prefix(&name) || leaf == name);
        }
        if is_current {
            let port = state_port(shared) as u16;
            match query_proxy_ip_once(port) {
                Ok(info) => {
                    layers.push(json!({"layer": "proxy_https", "label": "代理 HTTPS", "status": "ok", "detail": "经系统代理同一 mixed 端口的 HTTPS 查询成功（ip-api/ipinfo/ipify）"}));
                    layers.push(json!({"layer": "exit_ip", "label": "出口 IP", "status": "ok", "ip": info.get("ip"), "country": info.get("country"), "provider": info.get("provider"), "detail": "经当前节点实测的出口"}));
                }
                Err(e) => {
                    layers.push(json!({"layer": "proxy_https", "label": "代理 HTTPS", "status": "failed", "detail": e}));
                    layers.push(json!({"layer": "exit_ip", "label": "出口 IP", "status": "unknown", "detail": "代理 HTTPS 不通，无法确认出口"}));
                }
            }
        } else {
            let detail = if leaf.is_empty() { "当前没有选中节点".to_string() } else { format!("当前节点是「{}」；非当前节点不做切换验证", leaf) };
            layers.push(json!({"layer": "proxy_https", "label": "代理 HTTPS", "status": "unverified", "detail": detail}));
            layers.push(json!({"layer": "exit_ip", "label": "出口 IP", "status": "unverified", "detail": "仅当前节点可实测出口 IP"}));
        }
    }
    layers.push(json!({"layer": "throughput", "label": "持续吞吐", "status": "unverified", "detail": "持续吞吐需用 speedtest 多源下载实测；本通道不重复下载"}));
    Ok(json!({
        "name": name, "current": is_current, "generatedAt": now_ms(), "layers": layers,
        "note": "分层仅代表本机实测；不代表 YouTube 等第三方 CDN 实际播放能力",
    }))
}

/// P2-001：代理链路诊断（本地端口 → 代理 HTTPS → 出口 IP → 延迟趋势 → 最近吞吐）。不跑重下载、不承诺 4K。
fn link_diag(shared: &SharedState) -> Result<Value, String> {
    let running = core_running(shared);
    let port = state_port(shared) as u16;
    let mut layers: Vec<Value> = Vec::new();
    let tcp_ok = local_endpoint_alive("127.0.0.1", port);
    layers.push(json!({"layer": "local_port", "label": "本地混合端口监听", "status": if tcp_ok { "ok" } else { "failed" }, "detail": format!("127.0.0.1:{}", port)}));
    if !tcp_ok {
        return Ok(json!({"generatedAt": now_ms(), "coreRunning": running, "port": port, "status": "failed", "layers": layers,
            "note": "本地代理端口未监听，未做后续实测；不代表业务可用性"}));
    }
    let t0 = Instant::now();
    match query_proxy_ip_once(port) {
        Ok(info) => {
            let ms = t0.elapsed().as_millis() as u64;
            layers.push(json!({"layer": "proxy_https", "label": "代理 HTTPS 查询", "status": "ok", "latencyMs": ms,
                "detail": format!("经 127.0.0.1:{} 的 HTTPS 出口查询成功（{}ms）", port, ms)}));
            let (current, chain, _group) = current_chain().unwrap_or((String::new(), String::new(), String::new()));
            layers.push(json!({"layer": "exit_ip", "label": "出口 IP", "status": "ok", "ip": info.get("ip"),
                "country": info.get("country"), "city": info.get("city"), "provider": info.get("provider"),
                "node": strip_sub_prefix(&current), "chain": chain, "detail": "出口信息来自本机代理链路实测"}));
            if !current.is_empty() {
                let mut samples: Vec<u64> = Vec::new();
                let mut failed = 0u32;
                for i in 0..3 {
                    if i > 0 { std::thread::sleep(Duration::from_millis(150)); }
                    match delay_one_result(&current, 3000) {
                        Ok(d) if d > 0 => samples.push(d),
                        _ => failed += 1,
                    }
                }
                samples.sort();
                let (min, med, max) = if samples.is_empty() { (0, 0, 0) }
                    else { (samples[0], samples[samples.len() / 2], *samples.last().unwrap()) };
                let status = if samples.is_empty() { "failed" } else if failed > 0 { "degraded" } else { "ok" };
                layers.push(json!({"layer": "latency_trend", "label": "延迟趋势", "status": status,
                    "samplesMs": samples, "failedSamples": failed, "minMs": min, "medianMs": med, "maxMs": max,
                    "jitterMs": max.saturating_sub(min),
                    "detail": format!("连续 3 次节点延迟探测：成功 {} 次、超时/失败 {} 次", samples.len(), failed)}));
            } else {
                layers.push(json!({"layer": "latency_trend", "label": "延迟趋势", "status": "unknown", "detail": "未取到当前节点，无法测延迟"}));
            }
        }
        Err(e) => {
            let ms = t0.elapsed().as_millis() as u64;
            layers.push(json!({"layer": "proxy_https", "label": "代理 HTTPS 查询", "status": "failed", "latencyMs": ms, "detail": e}));
            layers.push(json!({"layer": "exit_ip", "label": "出口 IP", "status": "unknown", "detail": "代理 HTTPS 不通，无法读取出口"}));
            layers.push(json!({"layer": "latency_trend", "label": "延迟趋势", "status": "unknown", "detail": "代理 HTTPS 不通，未测"}));
        }
    }
    let last_speed = shared.lock_stats().last_proxy_speed.clone();
    match last_speed {
        Some(sp) => {
            let ok = sp.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
            layers.push(json!({"layer": "throughput", "label": "持续吞吐（最近一次测速）", "status": if ok { "ok" } else { "failed" },
                "mbps": sp.get("mbps"), "avgMbps": sp.get("avgMbps"), "err": sp.get("err"),
                "detail": "来自最近一次 speedtest 代理多源下载；需要最新数据请重新测速"}));
        }
        None => layers.push(json!({"layer": "throughput", "label": "持续吞吐", "status": "unverified",
            "detail": "尚未测速：运行 speedtest 后这里显示最近一次持续吞吐"})),
    }
    let has_failed = layers.iter().any(|l| l.get("status").and_then(|v| v.as_str()) == Some("failed"));
    let has_ok = layers.iter().any(|l| l.get("status").and_then(|v| v.as_str()) == Some("ok"));
    Ok(json!({
        "generatedAt": now_ms(), "coreRunning": running, "port": port,
        "status": if has_failed { "degraded" } else if has_ok { "ok" } else { "unknown" },
        "layers": layers,
        "note": "仅代表本机实测的代理链路（本地端口/代理 HTTPS/出口/延迟趋势/最近吞吐）；不代表 YouTube 等第三方 CDN 的 4K 播放能力，不对第三方结果作承诺",
    }))
}

fn build_diagnostics_bundle(shared: &SharedState) -> Value {
    let (state, run_snap, core_running_now, last_speed) = {
        let sh = lock_bg(shared);
        (sh.state.clone(), sh.runtime.run.snapshot(sh.runtime.core_pid), sh.runtime.core_pid > 0, sh.stats.last_proxy_speed.clone())
    };
    let port = state.get("port").and_then(|v| v.as_u64()).unwrap_or(MIXED_PORT as u64);
    let states = active_proxy_state_fresh();
    let owner = match proxy_owner(&states, port) {
        ProxyOwner::Ours => "ours", ProxyOwner::Off => "off", ProxyOwner::Other(_) => "other", ProxyOwner::Unknown => "unknown",
    };
    let proxy_other = match proxy_owner(&states, port) { ProxyOwner::Other(d) => d, _ => String::new() };
    let logs_dir = data_dir().join("logs");
    json!({
        "schema": 1,
        "generatedAt": now_ms(),
        "app": {"version": env!("CARGO_PKG_VERSION"), "os": std::env::consts::OS, "arch": std::env::consts::ARCH},
        "capabilities": {
            "globalScript": global_script_capability(),
            "youtube4k": {"supported": false, "detail": "不承诺第三方 CDN（YouTube 4K）结果；link-diag 仅报告本机代理链路分层实测"},
            "nodeHealth": {"supported": true, "detail": "configured/reachable 分层可测；proxy_https/exit_ip 仅当前节点实测；throughput 走 speedtest"},
        },
        "state": sanitize_diagnostics_state(&state),
        "runState": run_snap,
        "coreRunning": core_running_now,
        "systemProxy": {"owner": owner, "other": proxy_other, "activeService": active_service_name_fresh()},
        "tun": {"desired": state.get("tun").and_then(|v| v.as_bool()).unwrap_or(false), "runtimeTakenOver": tun_runtime_taken_over()},
        "helper": helper_integrity_report(shared),
        "transactions": tx_status_value(),
        "lastProxySpeed": last_speed,
        "logs": {
            "errorLog": tail_redacted_file(&logs_dir.join("error.log"), 128 * 1024, 200),
            "coreLog": tail_redacted_file(&logs_dir.join("core.log"), 64 * 1024, 120),
            "panicLog": tail_redacted_file(&logs_dir.join("panic.log"), 32 * 1024, 60),
        },
        "redaction": [
            "订阅 raw 与订阅 URL 不导出", "文本中 URL 仅保留 scheme://host，路径/查询参数替换为 /<redacted>",
            "Bearer 与 secret/token/password 等赋值替换为 <redacted>", "邮箱地址替换为 <email>",
            "globalScript/globalMerge/kernelConfigOverride 原文不导出（仅数量）",
        ],
    })
}

/// P2-005：导出脱敏诊断包到 data_dir/diagnostics/diag-<时间>-<pid>.json（0600 权限，只保留最近 10 份）。
fn export_diagnostics(shared: &SharedState) -> Result<Value, String> {
    let bundle = build_diagnostics_bundle(shared);
    let dir = data_dir().join("diagnostics");
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建诊断目录失败：{}", e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let path = dir.join(format!("diag-{}-{}.json", stamp, std::process::id()));
    let text = serde_json::to_string_pretty(&bundle).map_err(|e| format!("序列化诊断包失败：{}", e))?;
    let tmp = path.with_extension(format!("json.tmp-{}", std::process::id()));
    {
        use std::io::Write;
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp).map_err(|e| format!("写诊断包失败：{}", e))?;
        f.write_all(text.as_bytes()).map_err(|e| format!("写诊断包失败：{}", e))?;
        f.sync_all().map_err(|e| format!("同步诊断包失败：{}", e))?;
    }
    std::fs::rename(&tmp, &path).map_err(|e| { let _ = std::fs::remove_file(&tmp); format!("发布诊断包失败：{}", e) })?;
    if let Ok(rd) = std::fs::read_dir(&dir) {
        let mut files: Vec<(std::time::SystemTime, PathBuf)> = rd.filter_map(|e| e.ok()).filter_map(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            if n.starts_with("diag-") && n.ends_with(".json") { Some((e.metadata().ok()?.modified().ok()?, e.path())) } else { None }
        }).collect();
        files.sort_by(|a, b| a.0.cmp(&b.0));
        while files.len() > 10 {
            if let Some((_, p)) = files.first() { let _ = std::fs::remove_file(p); files.remove(0); }
        }
    }
    push_log(shared, &format!("已导出脱敏诊断包：{}（{} 字节）", path.display(), text.len()));
    Ok(json!({"path": path.to_string_lossy(), "bytes": text.len(), "redacted": true, "generatedAt": now_ms()}))
}
