const INTERNAL_DOMAINS: [&str; 8] = ["ip-api.com","ipinfo.io","api.ipify.org","speed.cloudflare.com","cachefly.cachefly.net","speedtest.tele2.net","proof.ovh.net","speed.hetzner.de"];
const SERVICE_DOMAINS: [&str; 42] = ["linkedin.com","licdn.com","github.com","githubusercontent.com","githubassets.com","github.io","bbc.com","bbc.co.uk","bbci.co.uk","youtube.com","youtu.be","googlevideo.com","ytimg.com","ggpht.com","youtube-nocookie.com","twitter.com","x.com","twimg.com","t.co","facebook.com","fbcdn.net","fb.com","messenger.com","whatsapp.com","whatsapp.net","wa.me","instagram.com","cdninstagram.com","abema.tv","abema.io","anthropic.com","claude.ai","openai.com","chatgpt.com","oaistatic.com","oaiusercontent.com","bing.com","google.com","googleapis.com","gstatic.com","googleusercontent.com","gmail.com"];
const DOMESTIC_DOMAINS: [&str; 37] = ["baidu.com","bdstatic.com","bcebos.com","baidupcs.com","qq.com","tencent.com","gtimg.cn","qpic.cn","weixin.qq.com","aliyun.com","alicdn.com","taobao.com","tmall.com","alibaba.com","antgroup.com","163.com","126.com","netease.com","bilibili.com","bilivideo.com","hdslb.com","weibo.com","sina.com.cn","zhihu.com","jd.com","360buyimg.com","douyin.com","byteimg.com","xiaohongshu.com","xhscdn.com","kuaishou.com","meituan.com","dianping.com","amap.com","autohome.com.cn","csdn.net","cn"];
fn is_domestic_host(host: &str) -> bool {
    host.ends_with(".cn") || DOMESTIC_DOMAINS.iter().any(|d| host == *d || host.ends_with(&format!(".{}", d)))
}
// 只按括号深度为 0 的逗号拆分：逻辑规则 AND/OR/NOT,((DOMAIN,a),(NETWORK,UDP)),策略 的内部逗号不拆
fn split_top_level(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i32;
    for ch in s.chars() {
        match ch {
            '(' => { depth += 1; cur.push(ch); }
            ')' => { depth -= 1; cur.push(ch); }
            ',' if depth == 0 => { out.push(cur.trim().to_string()); cur.clear(); }
            _ => cur.push(ch),
        }
    }
    out.push(cur.trim().to_string());
    out
}
fn subscription_rules(state: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for s in subs(state) {
        let doc = match parse_subscription(&s) { Some(d) => d, None => continue };
        for r in doc.get("rules").and_then(|v| v.as_array()).cloned().unwrap_or_default() {
            let r = match r.as_str() { Some(x) => x, None => continue };
            let mut parts = split_top_level(r);
            // 至少 类型,内容,策略 三段：缺策略段的脏规则（如 DOMAIN,example.com）若硬补 PROXY 会变
            // DOMAIN,PROXY，mihomo -t 校验整份配置失败，所有订阅都起不来，直接跳过
            if parts.len() < 3 { continue; }
            if parts[0].eq_ignore_ascii_case("MATCH") { continue; }
            let mut idx = parts.len() - 1;
            if parts[idx].eq_ignore_ascii_case("no-resolve") {
                if idx == 0 { continue; }
                idx -= 1;
            }
            if idx < 2 { continue; } // 策略必须在第 3 段及以后
            let target = parts[idx].to_uppercase();
            if !["DIRECT", "REJECT", "REJECT-DROP", "PASS"].contains(&target.as_str()) { parts[idx] = "PROXY".into(); }
            out.push(parts.join(","));
        }
    }
    out
}
fn build_rule_entries(state: &Value) -> Vec<(String, String)> {
    let mut e: Vec<(String, String)> = Vec::new();
    let add = |rule: String, source: &str, e: &mut Vec<(String, String)>| e.push((rule, source.to_string()));
    add("DOMAIN,localhost,DIRECT".into(), "内置", &mut e);
    add("IP-CIDR,127.0.0.0/8,DIRECT,no-resolve".into(), "内置", &mut e);
    for x in state.get("forcedProxyApps").and_then(|v| v.as_array()).cloned().unwrap_or_default() {
        if let Some(p) = x.get("process").and_then(|v| v.as_str()) {
            if !p.contains(',') { add(format!("PROCESS-NAME,{},PROXY", p), "TUN监听", &mut e); }
        }
    }
    for d in DOMESTIC_DOMAINS { add(format!("DOMAIN-SUFFIX,{},DIRECT", d), "国内直连", &mut e); }
    for d in INTERNAL_DOMAINS { add(format!("DOMAIN-SUFFIX,{},PROXY", d), "内置", &mut e); }
    for d in SERVICE_DOMAINS { add(format!("DOMAIN-SUFFIX,{},PROXY", d), "强制代理", &mut e); }
    for d in state.get("customRules").and_then(|v| v.as_array()).cloned().unwrap_or_default() {
        if let Some(d) = d.as_str() {
            add(if d.contains(',') { d.to_string() } else { format!("DOMAIN-SUFFIX,{},PROXY", d) }, "手动添加", &mut e);
        }
    }
    for r in subscription_rules(state) { add(r, "订阅自带", &mut e); }
    add("MATCH,PROXY".into(), "兜底", &mut e);
    let disabled: HashSet<String> = state.get("disabledRules").and_then(|v| v.as_array()).cloned().unwrap_or_default()
        .iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect();
    e.retain(|x| !disabled.contains(&x.0));
    e
}
fn build_rules(state: &Value) -> Vec<String> { build_rule_entries(state).into_iter().map(|x| x.0).collect() }

// 控制器密钥持久化复用，确保应用重启后仍能访问已运行的内核。
// 损坏文件先隔离，再以 create_new + fsync + hard_link(no-replace) 发布；并发启动读取胜出者。
// 若持久化不可用，使用 CSPRNG 生成仅本进程有效的密钥并记录错误，避免因文件损坏 panic。
static CONTROLLER_SECRET: OnceLock<Result<String, String>> = OnceLock::new();
fn valid_controller_secret(path: &Path) -> Option<String> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.file_type().is_file() { return None; }
    #[cfg(unix)] {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 { return None; }
    }
    let value = std::fs::read_to_string(path).ok()?;
    let value = value.trim();
    if value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()) { Some(value.to_string()) } else { None }
}
static CONTROLLER_SECRET_TMP_SEQ: AtomicU64 = AtomicU64::new(0);
fn persist_controller_secret(path: &Path, value: &str) -> Result<String, String> {
    let directory = path.parent().ok_or("控制器密钥路径没有父目录")?;
    std::fs::create_dir_all(directory).map_err(|e| format!("创建密钥目录失败：{}", e))?;
    let directory_meta = std::fs::symlink_metadata(directory).map_err(|e| format!("检查密钥目录失败：{}", e))?;
    if !directory_meta.file_type().is_dir() { return Err("控制器密钥目录不是普通目录或是符号链接".into()); }
    #[cfg(unix)] {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if directory_meta.uid() != unsafe { libc::geteuid() } { return Err("控制器密钥目录属主不正确".into()); }
        std::fs::set_permissions(directory, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("设置密钥目录权限失败：{}", e))?;
    }
    if let Some(existing) = valid_controller_secret(path) { return Ok(existing); }
    if std::fs::symlink_metadata(path).is_ok() {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let quarantine = path.with_file_name(format!("controller.secret.corrupt-{}-{}", std::process::id(), stamp));
        if let Err(e) = std::fs::rename(path, &quarantine) {
            // 另一个进程可能刚刚隔离并发布了新密钥；等待并读取胜出者。
            std::thread::sleep(Duration::from_millis(20));
            if let Some(winner) = valid_controller_secret(path) { return Ok(winner); }
            return Err(format!("隔离损坏的控制器密钥失败：{}", e));
        }
    }
    let seq = CONTROLLER_SECRET_TMP_SEQ.fetch_add(1, Ordering::SeqCst);
    let tmp = path.with_file_name(format!("controller.secret.tmp-{}-{}", std::process::id(), seq));
    let write_result = (|| -> std::io::Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)] { use std::os::unix::fs::OpenOptionsExt; options.mode(0o600); }
        let mut file = options.open(&tmp)?;
        file.write_all(value.as_bytes())?;
        file.sync_all()?;
        // hard_link 是原子 no-replace：并发首次启动时只有一个进程能发布密钥。
        std::fs::hard_link(&tmp, path)?;
        std::fs::remove_file(&tmp)?;
        Ok(())
    })();
    if let Err(e) = write_result {
        let _ = std::fs::remove_file(&tmp);
        if let Some(winner) = valid_controller_secret(path) { return Ok(winner); }
        return Err(format!("发布控制器密钥失败：{}", e));
    }
    if let Ok(dir) = std::fs::File::open(directory) { let _ = dir.sync_all(); }
    Ok(value.to_string())
}
fn controller_secret() -> Result<&'static str, String> {
    let result = CONTROLLER_SECRET.get_or_init(|| {
        let mut bytes = [0u8; 32];
        std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes))
            .map_err(|e| format!("无法从系统随机源获取 mihomo 控制器密钥，已拒绝启动内核：{}", e))?;
        let value: String = bytes.iter().map(|b| format!("{:02x}", b)).collect();
        let path = data_dir().join("controller.secret");
        match persist_controller_secret(&path, &value) {
            Ok(secret) => Ok(secret),
            Err(e) => {
                // 持久化异常时仅使用本进程 CSPRNG 密钥，并记录告警；绝不使用可预测值。
                let _ = std::fs::create_dir_all(data_dir());
                let _ = std::fs::OpenOptions::new().create(true).append(true).open(error_log_file())
                    .and_then(|mut f| writeln!(f, "[{}] controller secret persistence warning: {}", now_ms(), e));
                Ok(value)
            }
        }
    });
    result.as_ref().map(|s| s.as_str()).map_err(|e| e.clone())
}

// 安全项2（2026-12-27 审计修复）：globalMerge 与 save-kernel-config 共用同一份危险键黑名单。
// 这些键能开监听端口、换控制口/secret、让内核去拉外部 provider/UI、或覆盖订阅生成的
// 节点/分组/规则；任一入口放行都等于绕过另一入口的限制。检查递归到任意嵌套层级，
// 键名先小写并把 _ 归一为 -，防 External_UI 之类写法绕过。
const FORBIDDEN_CONFIG_KEYS: &[&str] = &[
    "mixed-port", "port", "socks-port", "redir-port", "tproxy-port", "bind-address",
    "external-controller", "external-controller-tls", "external-controller-unix",
    "external-ui", "external-ui-url", "external-ui-name", "secret", "tun", "listeners",
    "proxies", "proxy-groups", "rules", "proxy-providers", "rule-providers",
    "authentication", "skip-auth-prefixes", "script", "geox-url", "tls", "tunnels", "<<",
];
fn is_forbidden_config_key(key: &str) -> bool {
    let norm = key.trim().to_ascii_lowercase().replace('_', "-");
    FORBIDDEN_CONFIG_KEYS.contains(&norm.as_str())
}
// 递归找第一个危险键，返回点路径（如 dns.listeners / a[0].secret）；无则 None
fn find_forbidden_config_key(v: &Value, path: &str) -> Option<String> {
    match v {
        Value::Object(o) => {
            for (k, val) in o {
                let p = if path.is_empty() { k.clone() } else { format!("{}.{}", path, k) };
                if is_forbidden_config_key(k) { return Some(p); }
                if let Some(found) = find_forbidden_config_key(val, &p) { return Some(found); }
            }
            None
        }
        Value::Array(a) => {
            for (i, val) in a.iter().enumerate() {
                if let Some(found) = find_forbidden_config_key(val, &format!("{}[{}]", path, i)) { return Some(found); }
            }
            None
        }
        _ => None,
    }
}
// 应用已保存的 globalMerge / kernelConfigOverride 前剔除顶层危险键：
// 旧版本存下的危险内容在启动/热重载时也不能生效（保存入口另行拒绝并报错）。
fn strip_forbidden_config_keys(o: &mut Map<String, Value>) {
    // 递归剔除：顶层与任意嵌套层级的危险键（含 tunnels 与 YAML 合并键 <<）都不许生效，
    // 防旧存量用嵌套/合并键把 listeners/tunnels 塞进内核配置。
    o.retain(|k, _| !is_forbidden_config_key(k));
    for v in o.values_mut() { strip_forbidden_config_value(v); }
}
fn strip_forbidden_config_value(v: &mut Value) {
    match v {
        Value::Object(o) => strip_forbidden_config_keys(o),
        Value::Array(a) => { for item in a { strip_forbidden_config_value(item); } }
        _ => {}
    }
}
/// 配置权威字段（P1）：这些字段只由应用生成（infra_config + 订阅生成的
/// proxies/proxy-groups/rules），globalMerge / kernelConfigOverride 无论写什么，
/// build_config 最后都按权威快照回填。保存入口的黑名单是第一道，这里是生成时
/// 的第二道——旧版本存下的覆盖值、或黑名单没覆盖的 allow-lan/mode/log-level/
/// ipv6/dns/sniffer 等，也不能让界面状态与内核实际配置分裂。
const AUTHORITATIVE_CONFIG_KEYS: &[&str] = &[
    "mixed-port", "allow-lan", "mode", "log-level", "ipv6", "unified-delay",
    "external-controller", "secret", "tun", "sniffer", "dns",
    "proxies", "proxy-groups", "rules",
    "geodata-mode", "geo-auto-update", "geo-update-interval",
];
fn restore_authoritative_config(o: &mut Map<String, Value>, authoritative: &Map<String, Value>) {
    for key in AUTHORITATIVE_CONFIG_KEYS {
        match authoritative.get(*key) {
            Some(v) => { o.insert(key.to_string(), v.clone()); }
            None => { o.remove(*key); }
        }
    }
    // 监听/外部 UI 类一律不许用户配置新增（黑名单已剔，这里再兜底删）
    for key in ["listeners", "tunnels", "<<", "external-ui", "external-ui-url", "external-ui-name",
                "external-controller-tls", "external-controller-unix"] {
        o.remove(key);
    }
}
fn infra_config(state: &Value) -> Result<Value, String> {
    let dns_override = state.get("dnsOverride").and_then(|v| v.as_str()).unwrap_or("");
    let mut nameservers: Vec<Value> = Vec::new();
    if !dns_override.is_empty() { nameservers.push(json!(dns_override)); }
    for d in ["https://223.5.5.5/dns-query", "https://223.6.6.6/dns-query", "https://1.12.12.12/dns-query", "https://120.53.53.53/dns-query"] {
        nameservers.push(json!(d));
    }
    // TUN 参数（参考 ClashVerge）：state.tunSettings 可调，非法值一律回落默认值，不把坏值写进内核配置
    let ts = state.get("tunSettings").cloned().unwrap_or_else(|| json!({}));
    let tun_stack = match ts.get("stack").and_then(|v| v.as_str()).unwrap_or("mixed") {
        s @ ("system" | "gvisor" | "mixed" | "mips") => s, _ => "mixed" };
    let tun_dns_mode = match ts.get("dnsMode").and_then(|v| v.as_str()).unwrap_or("hijack") {
        s @ ("auto" | "disabled" | "native" | "hijack") => s, _ => "hijack" };
    let tun_device = ts.get("device").and_then(|v| v.as_str()).unwrap_or("utun").trim().to_string();
    let tun_device = if !tun_device.is_empty() && tun_device.len() <= 15 && tun_device.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') { tun_device } else { "utun".to_string() };
    let tun_mtu = ts.get("mtu").and_then(|v| v.as_u64()).filter(|m| (576..=9000).contains(m)).unwrap_or(1500);
    let tun_auto_route = ts.get("autoRoute").and_then(|v| v.as_bool()).unwrap_or(true);
    let tun_strict_route = ts.get("strictRoute").and_then(|v| v.as_bool()).unwrap_or(false);
    let tun_auto_detect = ts.get("autoDetectInterface").and_then(|v| v.as_bool()).unwrap_or(true);
    // DNS 模式映射：hijack/auto=TUN 开时劫持 any:53（auto 与 hijack 当前同效，保留选项）；native=不劫持走系统 DNS；disabled=关内核 DNS 且不劫持
    let tun_dns_hijack: Vec<Value> = if tun_dns_mode == "hijack" || tun_dns_mode == "auto" {
        ts.get("dnsHijack").and_then(|v| v.as_str()).unwrap_or("any:53").split(',')
            .map(|s| s.trim()).filter(|s| !s.is_empty()).map(|s| json!(s)).collect()
    } else { Vec::new() };
    let dns_enable = tun_dns_mode != "disabled";
    // 恢复包此处曾被截成裸 json!({...})) 导致整个工程无法编译；补回 Ok(...) 保持返回类型一致
    Ok(json!({
      "mixed-port": state.get("port").cloned().unwrap_or(json!(MIXED_PORT)),
      "allow-lan": state.get("allowLan").and_then(|v| v.as_bool()).unwrap_or(false),
      "mode": state.get("mode").cloned().unwrap_or(json!("rule")),
      "log-level": state.get("logLevel").cloned().unwrap_or(json!("warning")),
      "ipv6": state.get("ipv6").and_then(|v| v.as_bool()).unwrap_or(false),
      "external-controller": format!("127.0.0.1:{}", CONTROL_PORT), "secret": controller_secret()?, "unified-delay": true,
      "tun": {"enable": state.get("tun").and_then(|v| v.as_bool()).unwrap_or(false), "stack":tun_stack,"device":tun_device,"mtu":tun_mtu,
        "auto-route":tun_auto_route,"auto-detect-interface":tun_auto_detect,"dns-hijack":tun_dns_hijack,"strict-route":tun_strict_route,
        "endpoint-independent-nat":true,"udp-timeout":300,"route-exclude-address":["127.0.0.0/8"]},
      "sniffer": {"enable":true,"parse-pure-ip":true,"force-dns-mapping":true,"override-destination":false,
        "sniff":{"QUIC":{"ports":[443,8443]},"TLS":{"ports":[443,8443]},"HTTP":{"ports":[80,"8080-8880"],"override-destination":true}}},
      "dns": {"enable":dns_enable,"ipv6":state.get("ipv6").and_then(|v| v.as_bool()).unwrap_or(false),"listen":format!("127.0.0.1:{}", DNS_PORT),
        "enhanced-mode":"fake-ip","fake-ip-range":"198.20.0.1/16","fake-ip-filter-mode":"blacklist","prefer-h3":false,
        "respect-rules":false,"use-hosts":false,"use-system-hosts":false,
        "default-nameserver":["223.5.5.5","223.6.6.6","1.12.12.12","120.53.53.53"],
        "proxy-server-nameserver":["https://223.5.5.5/dns-query","https://223.6.6.6/dns-query","https://1.12.12.12/dns-query","https://120.53.53.53/dns-query"],
        "nameserver": nameservers, "nameserver-policy":{}, "fallback":[], "direct-nameserver":[],
        "direct-nameserver-follow-policy":false,
        "fallback-filter":{"geoip":true,"geoip-code":"CN","ipcidr":["240.0.0.0/4","0.0.0.0/32"],"domain":["+.google.com","+.facebook.com","+.youtube.com"]},
        "fake-ip-filter":["*.lan","*.local","*.arpa","time.*.com","ntp.*.com","+.market.xiaomi.com","localhost.ptlogin2.qq.com","*.msftncsi.com","www.msftconnecttest.com"]},
      "geodata-mode":true,"geo-auto-update":false,"geo-update-interval":24
    }))
}
fn build_config(shared: &SharedState) -> Result<Value, String> {
    let state = { let sh = lock_bg(&shared); sh.state.clone() };
    let mut proxies: Vec<Value> = Vec::new();
    let mut groups: Vec<Value> = Vec::new();
    let mut all_names: Vec<String> = Vec::new();
    let mut unsupported: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for s in subs(&state) {
        let sub_name = s.get("name").and_then(|v| v.as_str()).unwrap_or("订阅").to_string();
        let doc = match parse_subscription(&s) {
            Some(d) => d,
            None => {
                if s.get("raw").and_then(|v| v.as_str()).unwrap_or("").trim().is_empty() && s.get("url").and_then(|v| v.as_str()).map(|u| !u.trim().is_empty()).unwrap_or(false) {
                    push_log(shared, &format!("level=warning 订阅「{}」尚未下载完成（只有 URL 没有节点数据），下载完成后自动热重载生效", sub_name));
                } else {
                    push_log(shared, &format!("level=warning 订阅「{}」YAML 解析失败，已跳过这一条，其余订阅照常", sub_name));
                }
                continue;
            }
        };
        let mut names: Vec<String> = Vec::new();
        for p in doc.get("proxies").and_then(|v| v.as_array()).cloned().unwrap_or_default() {
            let pname = match p.get("name").and_then(|v| v.as_str()) { Some(n) if !n.is_empty() => n.to_string(), _ => continue };
            let ty = normalize_type(p.get("type").and_then(|v| v.as_str()).unwrap_or(""));
            if !SUPPORTED.contains(&ty.as_str()) {
                unsupported.push(format!("{}({})", pname, p.get("type").and_then(|v| v.as_str()).unwrap_or("无type")));
                continue;
            }
            let mut name = format!("[{}] {}", sub_name, pname);
            if seen.contains(&name) {
                let mut i = 2;
                while seen.contains(&format!("{} #{}", name, i)) { i += 1; }
                name = format!("{} #{}", name, i);
            }
            seen.insert(name.clone());
            let mut node = p.as_object().cloned().unwrap_or_default();
            node.insert("name".into(), json!(name));
            node.insert("type".into(), json!(ty));
            if !node.contains_key("udp") && !["http", "https"].contains(&ty.as_str()) { node.insert("udp".into(), json!(true)); }
            if ["vless", "vmess"].contains(&ty.as_str()) && !node.contains_key("xudp") { node.insert("xudp".into(), json!(true)); }
            proxies.push(Value::Object(node));
            names.push(name.clone());
            all_names.push(name);
        }
        if !names.is_empty() {
            groups.push(json!({"name": sub_name, "type":"select", "proxies": names, "disable-udp": false}));
        }
    }
    if !unsupported.is_empty() {
        let key = unsupported.join(",");
        let mut sh = lock_bg(&shared);
        if sh.last_unsupported_key != key {
            sh.last_unsupported_key = key;
            drop(sh);
            push_log(shared, &format!("level=warning 跳过内核不支持的节点 {} 个：{}", unsupported.len(), unsupported.join("、")));
        }
    }
    if proxies.is_empty() {
        // 内核与订阅独立（对标 CV：打开软件就起内核）：无订阅/无节点也生成
        // 只有 DIRECT 的空配置常驻，导入订阅后热重载换真节点，不杀内核。
        if !unsupported.is_empty() {
            push_log(shared, &format!("level=warning 订阅节点协议内核都不支持：{}，内核以直连空配置常驻", unsupported.join("、")));
        }
        all_names.push("DIRECT".into());
    }
    let us: Vec<String> = all_names.iter().filter(|n| is_us_node(n)).cloned().collect();
    let hk: Vec<String> = all_names.iter().filter(|n| is_hk_node(n)).cloned().collect();
    let mut smart_pool: Vec<String> = Vec::new();
    for n in us.iter().chain(hk.iter()) { if !smart_pool.contains(n) { smart_pool.push(n.clone()); } }
    // 粘性切换：全球智能是 select（不自动换），延迟由 AI专用/香港智能 url-test 每 300 秒测
    let mut smart_groups = vec![
        json!({"name":"全球智能","type":"select","proxies": if smart_pool.is_empty() { all_names.clone() } else { smart_pool },"disable-udp":false}),
        json!({"name":"香港智能","type":"url-test","proxies": if hk.is_empty() { all_names.clone() } else { hk },
          "url":"https://www.gstatic.com/generate_204","interval":300,"tolerance":50,"lazy":false,"disable-udp":false}),
        json!({"name":"AI专用","type":"url-test","proxies": if us.is_empty() { all_names.clone() } else { us },
          "url":"https://www.gstatic.com/generate_204","interval":300,"tolerance":50,"lazy":false,"disable-udp":false}),
    ];
    for g in groups.iter_mut() {
        if let Some(arr) = g.get_mut("proxies").and_then(|v| v.as_array_mut()) {
            let mut head: Vec<Value> = ["全球智能", "香港智能", "AI专用"].iter().map(|x| json!(x)).collect();
            head.append(arr);
            *arr = head;
        }
    }
    smart_groups.append(&mut groups);
    let group_names: Vec<String> = smart_groups.iter().filter_map(|g| g.get("name").and_then(|v| v.as_str()).map(|s| s.to_string())).collect();
    let mut all_groups = vec![
        json!({"name":"GLOBAL","type":"select","proxies": std::iter::once("PROXY".to_string()).chain(group_names.iter().cloned()).chain(std::iter::once("DIRECT".to_string())).collect::<Vec<_>>(),"disable-udp":false}),
        json!({"name":"PROXY","type":"select","proxies": group_names,"disable-udp":false}),
    ];
    all_groups.append(&mut smart_groups);
    let mut cfg = infra_config(&state)?;
    if let Some(o) = cfg.as_object_mut() {
        o.insert("proxies".into(), Value::Array(proxies));
        o.insert("proxy-groups".into(), Value::Array(all_groups));
        o.insert("rules".into(), json!(build_rules(&state)));
        // 权威快照在用户配置合并前拍下，合并后回填（见 AUTHORITATIVE_CONFIG_KEYS）
        let authoritative = o.clone();
        if let Some(raw) = state.get("globalMerge").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
            let m = parse_yaml(raw).filter(|v| v.is_object()).ok_or("已保存的 globalMerge YAML 无效，请在扩展配置中修复后再启动内核")?;
            if let Some(mo) = m.as_object() {
                let mut mo = mo.clone(); strip_forbidden_config_keys(&mut mo);
                for (k, v) in mo { o.insert(k, v); }
            }
        }
        if let Some(ov) = state.get("kernelConfigOverride").and_then(|v| v.as_object()) {
            let mut ov = ov.clone(); strip_forbidden_config_keys(&mut ov);
            for (k, v) in ov { o.insert(k, v); }
        }
        // 权威字段回填：端口/控制口/secret/TUN/DNS/模式/日志级别/节点/分组/规则等
        // 不允许 globalMerge / 内核高级配置覆盖，否则界面与内核实际配置分裂；
        // 自定义 listeners/external-ui 一律删除，不多开未受应用管理的入站端口。
        restore_authoritative_config(o, &authoritative);
    }
    Ok(cfg)
}
// 开发期工程 core/ 目录。CARGO_MANIFEST_DIR 是编译机上的源码路径（用户机上
// = ~/Desktop/VueClashMimoV1/src-tauri），release 包里绝不能碰：桌面是 macOS
// TCC 保护目录，每次启动 exists() 探它就弹「访问桌面文件夹」，adhoc 签名每次
// 打包身份都变、永远记不住授权。只许 debug 构建（tauri dev）用，release 只用
// 包内 resource_dir 的内核/geo。
#[cfg(debug_assertions)]
fn dev_core_dir() -> Option<PathBuf> {
    Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("core"))
}
#[cfg(not(debug_assertions))]
fn dev_core_dir() -> Option<PathBuf> { None }
fn core_bin(app: &Option<AppHandle>) -> PathBuf {
    let name = if cfg!(target_os = "macos") { "mihomo-darwin-arm64" } else if cfg!(target_os = "windows") { "mihomo-windows-amd64.exe" } else { "mihomo-linux-amd64" };
    if let Some(dev) = dev_core_dir() {
        let p = dev.join(name);
        if p.exists() { return p; }
    }
    if let Some(app) = app {
        if let Ok(res) = app.path().resource_dir() {
            let p = res.join("core").join(name);
            if p.exists() { return p; }
        }
    }
    // 兜底也绝不回桌面源码路径：指向数据目录不存在的内核，错误如实暴露
    data_dir().join("mihomo").join(name)
}
/// 运行时 geo 固定校验（审计修复）：与 scripts/fetch-core.mjs 同一固定 commit/哈希。
/// 内核 geo-auto-update 已关、geo-update 通道不再触发内核联网下载；数据目录里的
/// geo 文件每次写配置前复检 SHA-256，不符（旧版自动更新/被换）就用包内已验文件原子替换，
/// 包内文件本身哈希不符或缺失且现有文件也不符时报错，绝不使用未校验的 geo。
const PINNED_GEO: [(&str, &str); 2] = [
    ("geoip.dat", "ee2eef2e340ee28729eb2a81929e20fc4662a98151f893f1a04bf4b275606ffc"),
    ("geosite.dat", "5a67d1b24133ff2ca10a90297c80f4bc57cbb0d8363efe05b22a361f355011fd"),
];
fn file_sha256_hex(path: &Path) -> Option<String> {
    std::fs::read(path).ok().map(|b| crate::security::sha256_hex(&b))
}
fn ensure_pinned_geo_files(app: &Option<AppHandle>, dir: &Path) -> Result<(), String> {
    for (name, expected) in PINNED_GEO {
        let dest = dir.join(name);
        if file_sha256_hex(&dest).as_deref() == Some(expected) { continue; }
        let mut candidates: Vec<PathBuf> = dev_core_dir().map(|d| d.join("geo").join(name)).into_iter().collect();
        if let Some(app) = app {
            if let Ok(res) = app.path().resource_dir() { candidates.push(res.join("core").join("geo").join(name)); }
        }
        let src = candidates.into_iter().find(|p| file_sha256_hex(p).as_deref() == Some(expected))
            .ok_or_else(|| format!("Geo 数据库 {} 与固定版本 SHA-256 不符且包内无已校验副本，已拒绝使用未校验文件（请重新打包或运行 node scripts/fetch-core.mjs）", name))?;
        let tmp = dir.join(format!("{}.tmp-{}", name, std::process::id()));
        std::fs::copy(&src, &tmp).map_err(|e| format!("Geo 数据库 {} 恢复失败：{}", name, e))?;
        if file_sha256_hex(&tmp).as_deref() != Some(expected) {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("Geo 数据库 {} 恢复后 SHA-256 仍不符，已拒绝使用", name));
        }
        std::fs::rename(&tmp, &dest).map_err(|e| format!("Geo 数据库 {} 落盘失败：{}", name, e))?;
    }
    Ok(())
}
fn write_config(shared: &SharedState) -> Result<PathBuf, String> {
    let _tx = crate::config_tx::lock_tx();
    write_config_unlocked(shared)
}
// 进入配置事务必须已持有 config_tx::lock_tx()：生成→校验→备份/替换→热重载/回滚作为一个整体串行，
// 并发线程不再互相覆盖 config.yaml.bak 或中途插入。
fn write_config_unlocked(shared: &SharedState) -> Result<PathBuf, String> {
    let app = { let sh = lock_bg(&shared); sh.ui.app.clone() };
    let dir = data_dir().join("mihomo");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    // Geo 数据库随包带且固定校验：现有文件哈希不符就恢复包内已验副本（见 ensure_pinned_geo_files）
    ensure_pinned_geo_files(&app, &dir)?;
    // 配置事务（抄 Clash Verge executor）：生成→写临时文件→mihomo -t 校验→
    // 原子落盘（旧配置备份 .bak）。校验不过旧配置原样不动，内核继续跑旧的，永不写坏。
    // 二进制不存在时绝不跳过校验提交配置（2026-12-23 扫描修复）：直接报错，旧 config.yaml 原样保留
    let bin = core_bin(&app);
    if !bin.exists() { return Err(format!("找不到 mihomo 内核文件（配置未提交）：{}", bin.display())); }
    let cfg = build_config(shared)?;
    let text = to_yaml(&cfg);
    let fp = crate::config_tx::fingerprint(&text);
    let tmp = crate::config_tx::tmp_path(&dir);
    std::fs::write(&tmp, &text).map_err(|e| e.to_string())?;
    let cached = shared.lock_runtime().config_fingerprint;
    if fp != cached {
        let out = Command::new(&bin).args(crate::config_tx::validate_args(&dir, &tmp)).output();
        match out {
            Ok(o) if o.status.success() => {}
            Ok(o) => {
                let _ = std::fs::remove_file(&tmp);
                let detail = crate::config_tx::tail_lines(&String::from_utf8_lossy(&o.stderr), 3);
                let detail = if detail.is_empty() { crate::config_tx::tail_lines(&String::from_utf8_lossy(&o.stdout), 3) } else { detail };
                return Err(format!("配置校验没通过（mihomo -t），旧配置未动、内核继续跑旧配置：{}", detail));
            }
            Err(e) => { let _ = std::fs::remove_file(&tmp); return Err(format!("配置校验跑不起来，旧配置未动：{}", e)); }
        }
    }
    if let Err(e) = crate::config_tx::commit_atomic(&dir, &tmp) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    // 只有真正提交成功后才更新指纹（提交失败时缓存指纹必须仍与磁盘一致）
    shared.lock_runtime().config_fingerprint = fp;
    Ok(dir)
}
/// 配置事务提交：校验落盘后热重载；热重载失败回滚 .bak 并重载旧配置，网络不断。
fn reload_config_tx(shared: &SharedState) -> Result<(), String> {
    let _tx = crate::config_tx::lock_tx();
    write_config_unlocked(shared)?;
    match core_api("PUT", "/configs?force=true", Some(&json!({"path": config_file().to_string_lossy()}))) {
        Ok(_) => { apply_selection(shared); Ok(()) },
        Err(e) => {
            let dir = data_dir().join("mihomo");
            if crate::config_tx::rollback(&dir) {
                shared.lock_runtime().config_fingerprint = 0;
                let _ = core_api("PUT", "/configs?force=true", Some(&json!({"path": config_file().to_string_lossy()})));
                apply_selection(shared);
                push_log(shared, &format!("level=error 配置热重载失败，已回滚旧配置并重载：{}", e));
            }
            Err(format!("配置热重载失败，已回滚旧配置：{}", e))
        }
    }
}
fn static_proxies(state: &Value) -> Value {
    let mut proxies = Map::new();
    proxies.insert("DIRECT".into(), json!({"name":"DIRECT","type":"Direct","history":[]}));
    proxies.insert("REJECT".into(), json!({"name":"REJECT","type":"Reject","history":[]}));
    let mut sub_names: Vec<String> = Vec::new();
    let mut all_names: Vec<String> = Vec::new();
    let selected_group = state.get("selectedGroup").and_then(|v| v.as_str()).unwrap_or("");
    let selected_node = state.get("selectedNode").and_then(|v| v.as_str()).unwrap_or("");
    for sub in subs(state) {
        let sub_name = sub.get("name").and_then(|v| v.as_str()).unwrap_or("订阅").to_string();
        let doc = match parse_subscription(&sub) { Some(d) => d, None => continue };
        let mut names: Vec<String> = Vec::new();
        for node in doc.get("proxies").and_then(|v| v.as_array()).cloned().unwrap_or_default() {
            let pname = match node.get("name").and_then(|v| v.as_str()) { Some(n) if !n.is_empty() => n, _ => continue };
            let ty = normalize_type(node.get("type").and_then(|v| v.as_str()).unwrap_or(""));
            if !SUPPORTED.contains(&ty.as_str()) { continue; }
            let name = format!("[{}] {}", sub_name, pname);
            proxies.insert(name.clone(), json!({"name": name, "type": ty, "history": []}));
            names.push(name.clone()); all_names.push(name);
        }
        if !names.is_empty() {
            sub_names.push(sub_name.clone());
            let mut all: Vec<Value> = ["全球智能", "香港智能", "AI专用"].iter().map(|x| json!(x)).collect();
            all.extend(names.iter().map(|n| json!(n)));
            let now = if selected_group == sub_name && !selected_node.is_empty() { selected_node } else { "全球智能" };
            proxies.insert(sub_name.clone(), json!({"name": sub_name, "type":"Selector", "all": all, "now": now, "history": []}));
        }
    }
    let us: Vec<String> = all_names.iter().filter(|n| is_us_node(n)).cloned().collect();
    let hk: Vec<String> = all_names.iter().filter(|n| is_hk_node(n)).cloned().collect();
    let mut smart_pool: Vec<String> = Vec::new();
    for n in us.iter().chain(hk.iter()) { if !smart_pool.contains(n) { smart_pool.push(n.clone()); } }
    let smart_now = |members: &[String]| if members.iter().any(|m| m == selected_node) { selected_node.to_string() } else { String::new() };
    let global_all = if smart_pool.is_empty() { all_names.clone() } else { smart_pool.clone() };
    let global_now = { let n = smart_now(&smart_pool); if !n.is_empty() { n } else { global_all.first().cloned().unwrap_or_default() } };
    proxies.insert("全球智能".into(), json!({"name":"全球智能","type":"Selector","all":global_all,"now":global_now,"history":[]}));
    let hk_all = if hk.is_empty() { all_names.clone() } else { hk.clone() };
    proxies.insert("香港智能".into(), json!({"name":"香港智能","type":"URLTest","all":hk_all.clone(),"now":smart_now(&hk_all),"history":[]}));
    let us_all = if us.is_empty() { all_names.clone() } else { us.clone() };
    proxies.insert("AI专用".into(), json!({"name":"AI专用","type":"URLTest","all":us_all.clone(),"now":smart_now(&us_all),"history":[]}));
    let mut group_names = vec!["全球智能".to_string(), "香港智能".into(), "AI专用".into()];
    group_names.extend(sub_names.iter().cloned());
    let cur_group = if group_names.iter().any(|g| g == selected_group) { selected_group.to_string() }
        else { current_sub(state).and_then(|s| s.get("name").and_then(|v| v.as_str()).map(|x| x.to_string()))
            .unwrap_or_else(|| sub_names.first().cloned().unwrap_or_else(|| "全球智能".into())) };
    proxies.insert("PROXY".into(), json!({"name":"PROXY","type":"Selector","all":group_names.clone(),"now":cur_group,"history":[]}));
    let mut global = vec!["PROXY".to_string()]; global.extend(group_names); global.push("DIRECT".into());
    proxies.insert("GLOBAL".into(), json!({"name":"GLOBAL","type":"Selector","all":global,"now":"PROXY","history":[]}));
    json!({"proxies": proxies})
}

// ---- 内核控制接口（127.0.0.1:19092，纯 std HTTP）----
fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b { b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{:02X}", b)) }
    }
    out
}
// chunked 解码必须按字节切：chunk 大小是字节数，节点名含中文/emoji 时按字符数取会多读、
// 后续 chunk 全部错位，/proxies 这种大响应 JSON 解析失败变 {raw}，节点页就空了（2026-12-21 真机复现）。
fn decode_chunked(body: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let mut rest = body;
    loop {
        let Some(pos) = rest.windows(2).position(|w| w == b"\r\n") else { break };
        let size_line = String::from_utf8_lossy(&rest[..pos]).trim().to_string();
        // chunk 扩展（;ext）不参与大小
        let size = usize::from_str_radix(size_line.split(';').next().unwrap_or("").trim(), 16).unwrap_or(0);
        if size == 0 { break; }
        let after = &rest[pos + 2..];
        let take = size.min(after.len());
        out.extend_from_slice(&after[..take]);
        rest = &after[take..];
        if rest.starts_with(b"\r\n") { rest = &rest[2..]; }
        if take < size { break; }
    }
    out
}
fn parse_http_response(raw: &[u8]) -> (u16, Value) {
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n");
    let (head, body) = match split {
        Some(i) => (&raw[..i], &raw[i + 4..]),
        None => (raw, &[][..]),
    };
    let head_text = String::from_utf8_lossy(head).to_string();
    let status: u16 = head_text.lines().next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse().ok()).unwrap_or(0);
    let decoded = if head_text.to_lowercase().contains("transfer-encoding: chunked") {
        decode_chunked(body)
    } else { body.to_vec() };
    let text = String::from_utf8_lossy(&decoded).to_string();
    if text.trim().is_empty() { return (status, json!({})); }
    let value = serde_json::from_str(&text).unwrap_or_else(|_| json!({"raw": text}));
    (status, value)
}
fn http_local_status(method: &str, path: &str, body: Option<&Value>, timeout_ms: u64) -> Result<(u16, Value), String> {
    use std::net::TcpStream;
    let mut stream = TcpStream::connect_timeout(&format!("127.0.0.1:{}", CONTROL_PORT).parse().unwrap(), Duration::from_millis(timeout_ms))
        .map_err(|e| format!("内核接口连不上：{}", e))?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(timeout_ms)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(timeout_ms)));
    let data = body.map(|b| b.to_string()).unwrap_or_default();
    let req = format!("{} {} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        method, path, CONTROL_PORT, controller_secret()?, data.len(), data);
    stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).map_err(|e| e.to_string())?;
    Ok(parse_http_response(&raw))
}
fn http_local(method: &str, path: &str, body: Option<&Value>, timeout_ms: u64) -> Result<Value, String> {
    http_local_status(method, path, body, timeout_ms).and_then(|(status, v)| {
        if (200..300).contains(&status) { Ok(v) }
        else {
            let detail = v.get("message").and_then(Value::as_str).or_else(|| v.get("error").and_then(Value::as_str)).unwrap_or("");
            Err(format!("mihomo API 请求失败（HTTP {}）：{}", status, if detail.is_empty() { v.to_string() } else { detail.to_string() }))
        }
    })
}
fn core_api(method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
    http_local(method, path, body, 8000)
}
// 测速结果分类：Ok(>0)=延迟，Ok(0)=内核明确回的节点连不通/超时（真 Timeout，可隐藏），
// Err=基础设施失败（内核未起/端口冲突/接口连不上/内核里没这个节点/回包看不懂），
// 这种绝不能记成 Timeout 写进 delay/历史把节点藏掉，必须把真实错误写日志。
fn classify_delay_response(status: u16, body: &Value) -> Result<u64, String> {
    if let Some(d) = body.get("delay").and_then(|v| v.as_u64()) {
        return Ok(d);
    }
    let msg = body.get("message").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    match status {
        404 => Err(format!("内核里找不到这个节点（HTTP 404{}），配置可能不一致，未记 Timeout",
            if msg.is_empty() { String::new() } else { format!("：{}", msg) })),
        400 => Err(format!("测速请求被内核拒绝（HTTP 400{}），未记 Timeout",
            if msg.is_empty() { String::new() } else { format!("：{}", msg) })),
        s if s >= 400 => Ok(0), // 内核已响应且明确测速失败（503/504 等）= 节点真连不通
        _ => Err(format!("内核测速回包没有 delay（HTTP {}），未记 Timeout", status)),
    }
}
fn core_running(shared: &SharedState) -> bool {
    // root 内核不能只看 pid 记录：进程死了 pid 还在，界面假报运行中、轮询也不自愈。
    // kill -0 探活：成功或 Operation not permitted（root 进程）都算活，No such process 算死。
    let (elevated, pid) = { let sh = lock_bg(&shared); (sh.runtime.run.elevated, sh.runtime.core_pid) };
    if elevated {
        if pid == 0 { return false; }
        #[cfg(target_os = "macos")]
        {
            // 直接 libc::kill(pid,0) 系统调用探活（2026-12-23 性能修复）：旧写法每次 fork/exec /bin/kill，
            // 轮询每秒 1-2 次 + 每次 state/delay IPC 都 fork；EPERM=进程存在但无权限（root 内核）算活，ESRCH 才算死
            let rc = unsafe { libc::kill(pid as libc::pid_t, 0) };
            let alive = if rc == 0 { true } else {
                std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
            };
            if !alive {
                let mut sh = lock_bg(&shared);
                if sh.runtime.core_pid == pid { sh.runtime.core_pid = 0; sh.runtime.core_started_at = 0; sh.runtime.run.elevated = false; }
            }
            return alive;
        }
        #[cfg(not(target_os = "macos"))]
        return true;
    }
    let mut sh = lock_bg(&shared);
    match sh.runtime.core.as_mut() {
        Some(child) => match child.try_wait() { Ok(None) => true, _ => { sh.runtime.core = None; sh.runtime.core_pid = 0; sh.runtime.core_started_at = 0; false } },
        None => false,
    }
}


#[cfg(test)]
mod forbidden_config_key_tests {
    use super::*;
    #[test]
    fn forbidden_keys_found_recursively_and_normalized() {
        assert_eq!(find_forbidden_config_key(&json!({"proxy-providers": {}}), "").as_deref(), Some("proxy-providers"));
        assert_eq!(find_forbidden_config_key(&json!({"dns": {"listeners": []}}), "").as_deref(), Some("dns.listeners"));
        assert_eq!(find_forbidden_config_key(&json!({"a": [{"External_UI": "x"}]}), "").as_deref(), Some("a[0].External_UI"));
        assert_eq!(find_forbidden_config_key(&json!({"secret": "x"}), "").as_deref(), Some("secret"));
        assert_eq!(find_forbidden_config_key(&json!({"tunnels": []}), "").as_deref(), Some("tunnels"));
        assert_eq!(find_forbidden_config_key(&json!({"hosts": {"<<": {"tunnels": []}}}), "").as_deref(), Some("hosts.<<"));
        // 正常 merge 内容（dns/hosts/sniffer 等）不误伤
        assert_eq!(find_forbidden_config_key(&json!({"dns": {"nameserver": ["https://223.5.5.5/dns-query"]}, "hosts": {"a.com": "1.2.3.4"}}), ""), None);
    }
    #[test]
    fn strip_removes_only_forbidden_top_level() {
        let mut o = json!({"listeners": [], "tunnels": [], "external-ui": "x", "dns": {"enable": true, "listeners": []},
            "hosts": {"<<": {"a.com": "1.2.3.4"}, "b.com": "5.6.7.8"}, "mode": "rule"})
            .as_object().cloned().unwrap();
        strip_forbidden_config_keys(&mut o);
        assert!(!o.contains_key("listeners") && !o.contains_key("tunnels") && !o.contains_key("external-ui"));
        assert!(o["dns"].get("listeners").is_none() && o["hosts"].get("<<").is_none());
        assert_eq!(o["hosts"]["b.com"], "5.6.7.8");
        assert!(o.contains_key("dns") && o.contains_key("mode"));
    }
    #[test]
    fn authoritative_fields_restored_after_user_merge() {
        let authoritative = json!({"mixed-port": 47617, "mode": "rule", "log-level": "warning",
            "allow-lan": false, "dns": {"listen": "127.0.0.1:1055"}, "tun": {"enable": false},
            "proxies": [{"name": "a"}], "rules": ["MATCH,PROXY"]}).as_object().cloned().unwrap();
        let mut o = json!({"mixed-port": 7897, "mode": "global", "log-level": "debug",
            "allow-lan": true, "dns": {"listen": "0.0.0.0:53"}, "tun": {"enable": true},
            "proxies": [], "rules": ["MATCH,DIRECT"], "listeners": [{"port": 9999}],
            "external-ui": "x", "hosts": {"a.com": "1.2.3.4"}}).as_object().cloned().unwrap();
        restore_authoritative_config(&mut o, &authoritative);
        assert_eq!(o["mixed-port"], 47617);
        assert_eq!(o["mode"], "rule");
        assert_eq!(o["allow-lan"], false);
        assert_eq!(o["dns"]["listen"], "127.0.0.1:1055");
        assert_eq!(o["tun"]["enable"], false);
        assert_eq!(o["proxies"][0]["name"], "a");
        assert!(!o.contains_key("listeners") && !o.contains_key("external-ui"));
        // 非权威字段（hosts 等用户扩展）保留
        assert_eq!(o["hosts"]["a.com"], "1.2.3.4");
    }
}
