// VueClashMimo V1 后端（Tauri + Rust）
// 界面与 Electron 版完全一致（Vue App.vue 原样复用），后端逻辑逐项移植自 Electron main.js：
// 订阅/分组/规则/DNS/TUN/系统代理/终端注入/粘性切换/流量统计/代理IP/测速/日志，行为保持一致。
// V2 与 V1 完全分开：独立数据目录（~/Library/Application Support/VueClashMimoV1）、独立端口组
// （混合 47617/控制 19092/DNS 1055/查IP 47618起，V1 是 44617/19090/1053/44618起），控件/设置/流量/日志互不影响。
// 唯一保留：首次启动从 V1 只复制订阅（含 URL 与已下载节点），之后两版订阅各自独立、互不回写。
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use crate::runstate::{ProxyState, RunState};
use crate::system_command::{run_cmd, run_cmd_timeout};

// ---- 2026-12-27 物理拆分（P3）：app.rs 业务按领域拆到 app_parts/*.rs，include! 展开在同一模块作用域，
// 零可见性/行为变化；拆分顺序与原文件完全一致（Node 契约测试把 include 展开后得到原文）。----
include!("app_parts/base.rs");
include!("app_parts/state_persist.rs");
include!("app_parts/tx.rs");
include!("app_parts/traffic.rs");
include!("app_parts/log_and_threads.rs");
include!("app_parts/config_and_core.rs");
include!("app_parts/proxy_system.rs");
include!("app_parts/node_switch.rs");
include!("app_parts/core_tun.rs");
include!("app_parts/probe_network.rs");
include!("app_parts/ipc_dispatch.rs");
include!("app_parts/diagnostics.rs");
include!("app_parts/hot_update.rs");
include!("app_parts/bridge.rs");
include!("app_parts/lifecycle.rs");
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn port_validation() {
        assert_eq!(validate_port(&json!(47617)).unwrap(), 47617);
        assert!(validate_port(&json!(44617)).is_err());
        assert!(validate_port(&json!(19092)).is_err());
        assert!(validate_port(&json!(1055)).is_err());
        assert!(validate_port(&json!(47618)).is_err());
        assert!(validate_port(&json!(47638)).is_err()); // 热更新端口不许设成混合端口
        assert!(validate_port(&json!(47639)).is_err()); // 单实例端口不许设成混合端口
        assert!(validate_port(&json!(7897)).is_err());
        assert!(validate_port(&json!(80)).is_err());
        assert!(validate_port(&json!(70000)).is_err());
    }

    #[test]
    fn delay_classify_infra_not_timeout() {
        // 真延迟 / 真 Timeout（内核明确回失败）才进结果表
        assert_eq!(classify_delay_response(200, &json!({"delay": 123})).unwrap(), 123);
        assert_eq!(classify_delay_response(200, &json!({"delay": 0})).unwrap(), 0);
        assert_eq!(classify_delay_response(504, &json!({"message": "timeout"})).unwrap(), 0);
        assert_eq!(classify_delay_response(503, &json!({"message": "dial error"})).unwrap(), 0);
        // 基础设施/配置问题不许记 Timeout
        assert!(classify_delay_response(404, &json!({"message": "proxy not found"})).is_err());
        assert!(classify_delay_response(400, &json!({"message": "bad request"})).is_err());
        assert!(classify_delay_response(200, &json!({})).is_err());
        assert!(classify_delay_response(0, &json!({"raw": "garbage"})).is_err());
    }
    #[test]
    fn chunked_chinese_nodes() {
        // /proxies 大响应 chunked + 中文节点名：按字节解码，JSON 必须完整解析（旧版按字符取错位变 {raw}，节点页空）
        let body = "{\"proxies\":{\"Ghepler\":{\"name\":\"Ghepler\",\"all\":[\"[Ghepler] 🇭🇰 香港05\",\"[Ghepler] 美国洛杉矶2\"]}}}";
        let bytes = body.as_bytes();
        let (a, b) = bytes.split_at(17); // 切在多字节字符中间也必须拼回
        let mut raw = format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Type: application/json\r\n\r\n{:x}\r\n", a.len()).into_bytes();
        raw.extend_from_slice(a); raw.extend_from_slice(format!("\r\n{:x}\r\n", b.len()).as_bytes());
        raw.extend_from_slice(b); raw.extend_from_slice(b"\r\n0\r\n\r\n");
        let (status, v) = parse_http_response(&raw);
        assert_eq!(status, 200);
        assert_eq!(v["proxies"]["Ghepler"]["all"][0], "[Ghepler] 🇭🇰 香港05");
        assert_eq!(v["proxies"]["Ghepler"]["all"][1], "[Ghepler] 美国洛杉矶2");
        // 非 chunked 照常
        let raw2 = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}", bytes.len(), body).into_bytes();
        assert_eq!(parse_http_response(&raw2).1["proxies"]["Ghepler"]["name"], "Ghepler");
    }
    #[test]
    fn port_conflict_message() {
        let m = port_conflict_error(&[47617, 19092]);
        assert!(m.contains("端口冲突") && m.contains("47617") && m.contains("19092"));
    }
    #[test]
    fn single_instance_handshake() {
        let n = single_nonce();
        assert_eq!(n.len(), 32);
        assert!(is_focus_request(&format!("ClashMimoGPTV1 focus {}\n", n)));
        assert_eq!(focus_nonce(&format!("ClashMimoGPTV1 focus {}\n", n)), Some(n.as_str()));
        assert!(!is_focus_request("ClashMimoGPTV1 focus\n")); // 无 nonce 的旧式/伪造握手不认
        assert!(!is_focus_request("ClashMimoGPTV1 ok"));
        assert!(!is_focus_request("hello"));
        assert!(is_focus_response(&format!("ClashMimoGPTV1 ok {}\n", n), &n));
        assert!(!is_focus_response("ClashMimoGPTV1 ok\n", &n)); // 固定回复骗不过 nonce
        assert!(!is_focus_response(&format!("ClashMimoGPTV1 ok {}", single_nonce()), &n));
        assert!(!is_focus_response(&format!("ClashMimoGPTV1 focus {}", n), &n));
    }

    #[test]
    fn hot_resolve_path() {
        let dist = Path::new("/tmp/dist");
        assert_eq!(hot_resolve(dist, "/").unwrap(), Path::new("/tmp/dist/index.html"));
        assert_eq!(hot_resolve(dist, "/assets/index-abc.js?v=1").unwrap(), Path::new("/tmp/dist/assets/index-abc.js"));
        assert!(hot_resolve(dist, "/../state.json").is_none());
        assert!(hot_resolve(dist, "/%2e%2e/state.json").is_none());
        assert_eq!(hot_mime(Path::new("a.js")), "text/javascript; charset=utf-8");
    }
    #[test]
    fn node_region() {
        assert!(is_us_node("[JHelp] 美国硅谷 08"));
        assert!(!is_us_node("[JHelp] 日本东京 01"));
        assert!(is_hk_node("[JHelp] 香港 04"));
    }
    #[test]
    fn rule_normalize() {
        assert_eq!(normalize_rule("DOMAIN-SUFFIX,example.com,PROXY").unwrap(), "DOMAIN-SUFFIX,example.com,PROXY");
        assert_eq!(normalize_rule("match,direct").unwrap(), "MATCH,DIRECT");
        assert!(normalize_rule("FOO,x,PROXY").is_none());
    }
    #[test]
    fn tun_takeover_split_routes() {
        // macOS mihomo auto-route：default 仍走 en1，分流 0/1+128.0/1 走 utun
        let ifc = "en1: flags=8863<UP> mtu 1500\n\tinet 192.168.1.10 netmask 0xffffff00\nutun4: flags=8051<UP> mtu 1500\n\tinet 198.20.0.1 --> 198.20.0.1 netmask 0xffff0000\n";
        let netstat = "Destination Gateway Flags Netif Expire\ndefault 192.168.1.1 UGScg en1\n0/1 link#21 UCS utun4\n128.0/1 link#21 UCS utun4\n";
        let route = "   gateway: 192.168.1.1\n  interface: en1\n";
        assert_eq!(tun_takeover_iface(ifc, netstat, route).as_deref(), Some("utun4"));
        // 只有一条分流路由不算接管
        let netstat1 = "default 192.168.1.1 UGScg en1\n0/1 link#21 UCS utun4\n";
        assert_eq!(tun_takeover_iface(ifc, netstat1, route), None);
        // 无 198.20.0.1 的 utun 不算（CV 的 198.18 utun 不能冒充）
        let ifc_cv = "utun3: flags=8051<UP> mtu 1500\n\tinet 198.18.0.9 --> 198.18.0.9 netmask 0xfffe0000\n";
        assert_eq!(tun_takeover_iface(ifc_cv, netstat, route), None);
        // default 直接走 utun 也算
        let route_utun = "  interface: utun4\n";
        assert_eq!(tun_takeover_iface(ifc, "", route_utun).as_deref(), Some("utun4"));
        // 真机 2026-12-22 12:14 实测：route-exclude 127/8 时拆成多条分流路由，
        // 网关 198.20.0.1 走 utun7，default 仍 en1 —— 必须判接管（旧两条 /1 判定误杀）
        let ifc7 = "en1: flags=8863<UP> mtu 1500\n\tinet 192.168.5.10 netmask 0xffffff00\nutun7: flags=8051<UP> mtu 1500\n\tinet 198.20.0.1 --> 198.20.0.1 netmask 0xffff0000\n";
        let netstat_real = "Destination Gateway Flags Netif Expire\ndefault 192.168.5.1 UGScg en1\n1 198.20.0.1 UGSc utun7\n2/7 198.20.0.1 UGSc utun7\n4/6 198.20.0.1 UGSc utun7\n8/5 198.20.0.1 UGSc utun7\n16/4 198.20.0.1 UGSc utun7\n32/3 198.20.0.1 UGSc utun7\n64/2 198.20.0.1 UGSc utun7\n128.0/1 198.20.0.1 UGSc utun7\n198.20/16 link#21 UCS utun7\n";
        assert_eq!(tun_takeover_iface(ifc7, netstat_real, route).as_deref(), Some("utun7"));
        // 只有零星细路由走 utun 不算接管
        let netstat_thin = "default 192.168.5.1 UGScg en1\n198.20/16 link#21 UCS utun7\n";
        assert_eq!(tun_takeover_iface(ifc7, netstat_thin, route), None);
    }
    #[test]
    fn majority_pick() {
        assert_eq!(majority(&["a".into(), "b".into(), "a".into()]), "a");
    }
    #[test]
    fn config_groups() {
        let mut state = default_state();
        state["subscriptions"] = json!([{"id":"s1","name":"JHelp","raw":"proxies:\n  - name: 美国01\n    type: vless\n    server: a.com\n    port: 443\n    uuid: u1\n  - name: 香港01\n    type: shadowsocks\n    server: b.com\n    port: 8388\n    cipher: aes-128-gcm\n    password: p\nrules:\n  - DOMAIN-SUFFIX,example.com,DIRECT\n  - MATCH,PROXY\n"}]);
        let shared: SharedState = Arc::new(Shared::new(state, vec![], RunState::default()));
        let cfg = build_config(&shared).unwrap();
        let groups = cfg["proxy-groups"].as_array().unwrap();
        assert_eq!(groups[0]["name"], "GLOBAL");
        assert_eq!(groups[1]["name"], "PROXY");
        assert!(groups.iter().any(|g| g["name"] == "全球智能" && g["type"] == "select"));
        assert_eq!(cfg["proxies"][1]["type"], "ss");
        assert_eq!(cfg["mixed-port"], 47617);
        assert_eq!(cfg["external-controller"], "127.0.0.1:19092");
        assert_eq!(cfg["dns"]["listen"], "127.0.0.1:1055");
        let rules = cfg["rules"].as_array().unwrap();
        assert_eq!(rules.last().unwrap(), "MATCH,PROXY");
    }
    #[test]
    fn subscription_rules_skip_dirty_and_keep_logical() {
        // 缺策略段的脏规则（DOMAIN,example.com / DOMAIN,c.com,no-resolve）必须跳过，
        // 否则补成 DOMAIN,PROXY 会让 mihomo -t 整份配置失败；逻辑规则内部逗号不能被拆坏
        let state = json!({"subscriptions":[{"raw":"rules:\n  - DOMAIN,example.com\n  - DOMAIN,b.com,DIRECT\n  - DOMAIN,c.com,no-resolve\n  - AND,((DOMAIN,a.com),(NETWORK,UDP)),REJECT\n  - IP-CIDR,1.2.3.4/32,DIRECT,no-resolve\n  - DOMAIN-SUFFIX,d.com,某分组\n  - MATCH,PROXY\n"}]});
        let r = subscription_rules(&state);
        assert_eq!(r, vec![
            "DOMAIN,b.com,DIRECT".to_string(),
            "AND,((DOMAIN,a.com),(NETWORK,UDP)),REJECT".to_string(),
            "IP-CIDR,1.2.3.4/32,DIRECT,no-resolve".to_string(),
            "DOMAIN-SUFFIX,d.com,PROXY".to_string(),
        ]);
        assert_eq!(split_top_level("AND,((DOMAIN,a),(NETWORK,UDP)),REJECT"), vec!["AND", "((DOMAIN,a),(NETWORK,UDP))", "REJECT"]);
    }
    #[test]
    fn hot_read_line_limited() {
        let mut ok = std::io::Cursor::new(b"GET / HTTP/1.1\r\n".to_vec());
        assert_eq!(read_line_limited(&mut ok, 64).as_deref(), Some("GET / HTTP/1.1\r\n"));
        let mut long = std::io::Cursor::new(vec![b'a'; 200]);
        assert!(read_line_limited(&mut long, 64).is_none());
        let mut none = std::io::Cursor::new(Vec::<u8>::new());
        assert!(read_line_limited(&mut none, 64).is_none());
    }
    #[test]
    fn own_tun_ipv6_is_not_foreign_and_ipv6_release_is_verified() {
        let ifc = "utun7: flags=8051<UP> mtu 1500\n\tinet 198.20.0.1 --> 198.20.0.1 netmask 0xffff0000\n\tinet6 2001:db8::7 prefixlen 64\n";
        let ns4 = "default 192.168.1.1 UGScg en1\n";
        let ns6 = "default fe80::1%utun7 UGScg utun7\n2001::/16 fe80::1%utun7 UGSc utun7\n";
        assert_eq!(foreign_tun_takeover(ifc, ns4, ns6, "interface: en1\n", "interface: utun7\n", false, true), None);
        assert_eq!(own_tun_iface(ifc).as_deref(), Some("utun7"));
        assert!(tun_ipv6_routes_on_iface(ns6, "", "utun7"));
        assert!(tun_ipv6_routes_on_iface("", "interface: utun7\n", "utun7"));
        assert!(!tun_ipv6_routes_on_iface("default fe80::1%en1 UGScg en1\n", "interface: en1\n", "utun7"));
    }
    #[test]
    fn dead_local_proxy_not_conflict() {
        // 本机端口活着才算别的代理占用；退出软件留下的失效端口（如 7897）不算冲突
        let l = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        assert!(local_endpoint_alive("127.0.0.1", port));
        drop(l);
        assert!(!local_endpoint_alive("127.0.0.1", port));
        assert!(!local_endpoint_alive("127.0.0.1", 0));
        assert!(local_endpoint_alive("10.0.0.1", 7897)); // 非本机地址按活着算，不误覆盖
    }
    #[test]
    fn mutual_exclusion_helpers() {
        // 其他活着的代理（Clash Verge 198.18 utun6 + 覆盖路由）算外部 TUN 接管
        let ifc = "utun6: flags=8051<UP> mtu 1500\n\tinet 198.18.0.9 --> 198.18.0.9 netmask 0xfffe0000\n";
        let ns = "Destination Gateway Flags Netif Expire\ndefault 192.168.5.1 UGScg en1\n0/1 link#21 UCS utun6\n128.0/1 link#21 UCS utun6\n";
        let rt_en = "  interface: en1\n";
        let ns_en = "default 192.168.5.1 UGScg en1\n";
        let rt_none = "";
        assert_eq!(foreign_tun_takeover(ifc, ns, ns_en, rt_en, rt_en, false, false).as_deref(), Some("utun6"));
        // 本软件自己的 198.20.0.1 utun 不算外部
        let ifc_ours = "utun7: flags=8051<UP> mtu 1500\n\tinet 198.20.0.1 --> 198.20.0.1 netmask 0xffff0000\n";
        let ns_ours = ns.replace("utun6", "utun7");
        assert_eq!(foreign_tun_takeover(ifc_ours, &ns_ours, ns_en, rt_en, rt_en, false, false), None);
        // 无 inet 的空 utun 不算接管
        assert_eq!(foreign_tun_takeover("utun2: flags=8051<UP,POINTOPOINT> mtu 1380\n", ns_en, ns_en, rt_en, rt_en, false, false), None);
        // default 直接走外部 utun 也算
        assert_eq!(foreign_tun_takeover(ifc, "default 198.18.0.1 UGScg utun6\n", ns_en, "  interface: utun6\n", rt_en, false, false).as_deref(), Some("utun6"));
        // IPv6-only 接管（utun 有全局 IPv6 + netstat6 default 走它）也识别；有其他代理进程归属明确
        let ifc6 = "utun5: flags=8051<UP,POINTOPOINT> mtu 1500\n\tinet6 2001:db8::2 prefixlen 64\n";
        let ns6 = "default fe80::1%utun5 UGScg utun5\n";
        assert_eq!(foreign_tun_takeover(ifc6, ns_en, ns6, rt_en, rt_none, false, true).as_deref(), Some("utun5"));
        // 仅系统 VPN 连通、无其他代理进程 → 不算外部代理（不误判 macOS 系统 VPN）
        assert_eq!(foreign_tun_takeover(ifc6, ns_en, ns6, rt_en, rt_none, true, false), None);
        // VPN 连接同时存在 Clash Verge 等其他代理进程 → 保守按外部占用处理
        assert_eq!(foreign_tun_takeover(ifc6, ns_en, ns6, rt_en, rt_none, true, true).as_deref(), Some("utun5"));
        // 归属未知但确实接管路由 → 保守报占用（提示里标“未知 utun”）
        assert!(foreign_tun_takeover(ifc6, ns_en, ns6, rt_en, rt_none, false, false).map(|s| s.starts_with("utun5")).unwrap_or(false));
        // 仅 netstat6 里出现 ::/0 大前缀路由，没有 route6 default 也算 IPv6 接管
        let ns6_big = "::/0 fe80::1%utun5 UGScg utun5\n";
        assert_eq!(foreign_tun_takeover(ifc6, ns_en, ns6_big, rt_en, rt_none, false, true).as_deref(), Some("utun5"));
        // 主用服务指向外部活端口 = 被占用；指向本软件或死端口不算
        let l = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let p = l.local_addr().unwrap().port();
        let other = json!([{"service":"Wi-Fi","active":true,"web":{"enabled":true,"host":"127.0.0.1","port":p}}]);
        let live = other_live_proxies(&other, 47617);
        assert_eq!(live.len(), 1);
        assert!(live[0].contains(&format!("127.0.0.1:{}", p)));
        let ours = json!([{"service":"Wi-Fi","active":true,"web":{"enabled":true,"host":"127.0.0.1","port":47617}}]);
        assert!(other_live_proxies(&ours, 47617).is_empty());
        // 非主用服务（active:false）上的外部代理不影响判定
        let inactive = json!([{"service":"10G网线","active":false,"web":{"enabled":true,"host":"127.0.0.1","port":p}}]);
        assert!(other_live_proxies(&inactive, 47617).is_empty());
        drop(l);
        assert!(other_live_proxies(&other, 47617).is_empty()); // 死端口不算占用
    }
    #[test]
    fn proxy_lease_tracks_only_our_protocols() {
        // 租约只记录实际指向本软件的协议：同一服务里被别的代理写进去的 7897 不算本软件租约
        let st = json!({"service":"Wi-Fi","active":true,
            "web":{"enabled":true,"host":"127.0.0.1","port":47617},
            "secure":{"enabled":true,"host":"127.0.0.1","port":7897},
            "socks":{"enabled":false,"host":"","port":0}});
        let lease = ProxyLease::from_state("Wi-Fi".into(), "127.0.0.1".into(), 47617, 7, &st);
        assert_eq!(lease.service, "Wi-Fi");
        assert_eq!(lease.port, 47617);
        assert_eq!(lease.generation, 7);
        assert!(lease.web && !lease.secure && !lease.socks && lease.any());
        assert!(lease.has("web") && !lease.has("secure") && !lease.has("socks") && !lease.has("other"));
        let none = ProxyLease::from_state("Wi-Fi".into(), "127.0.0.1".into(), 47617, 7, &json!({"active":true,"web":{"enabled":false}}));
        assert!(!none.any());
        // 部分协议属于 V2、部分被外部改写：关闭时只应关属于 V2 的协议
        assert!(kind_ours(&st, "web", 47617));
        assert!(!kind_ours(&st, "secure", 47617));
        assert!(!kind_ours(&st, "web", 7897));
    }
    #[test]
    fn terminal_env_strip_and_previous_restore_rules() {
        let sig = |p: u64| format!("export http_proxy=http://127.0.0.1:{} https_proxy=http://127.0.0.1:{} all_proxy=socks5://127.0.0.1:{} no_proxy=localhost,127.0.0.1,*.local", p, p, p);
        // 多组标记块 + 用户内容保留
        let txt = format!("export A=1\n{}\n{}\n{}\nexport B=2\n{}\n{}\n{}\n", MARK, sig(47617), MARK_END, MARK, sig(47617), MARK_END);
        assert_eq!(strip_terminal_env_block(&txt), "export A=1\nexport B=2\n");
        // 缺 END 的残缺块：只删签名行，后面用户内容不吞
        let txt = format!("export A=1\n{}\n{}\nexport B=2\n", MARK, sig(47617));
        assert_eq!(strip_terminal_env_block(&txt), "export A=1\nexport B=2\n");
        // 孤儿 END + 只剩签名行（旧端口残留）
        let txt = format!("{}\n{}\nexport A=1\n", MARK_END, sig(47617));
        assert_eq!(strip_terminal_env_block(&txt), "export A=1\n");
        // 用户自己单变量行不误删；接管前签名行豁免保留
        let user = "export http_proxy=http://127.0.0.1:7897\n";
        assert_eq!(strip_terminal_env_block(user), user);
        let prev = sig(7897);
        let txt = format!("{}\n{}\n{}\n{}\n", prev, MARK, sig(47617), MARK_END);
        assert_eq!(strip_terminal_env_block_except(&txt, &[prev.clone()]), format!("{}\n", prev));
        // 还原判定：未启用/本软件端口不还原，非本机启用项可还原
        assert!(previous_proxy_restorable(&json!({"enabled":false,"host":"127.0.0.1","port":7897}), 47617).is_none());
        assert!(previous_proxy_restorable(&json!({"enabled":true,"host":"127.0.0.1","port":47617}), 47617).is_none());
        assert_eq!(previous_proxy_restorable(&json!({"enabled":true,"host":"192.168.1.1","port":8080}), 47617), Some(("192.168.1.1".to_string(), 8080)));
        assert_eq!(parse_bypass_domains("localhost\n127.0.0.1\n*.local\n"), vec!["localhost", "127.0.0.1", "*.local"]);
        assert!(parse_bypass_domains("There aren't any bypass domains set on Wi-Fi.\n").is_empty());
    }
    #[test]
    fn helper_status_parser_rejects_malformed_protocol() {
        let hash = "a".repeat(64);
        assert_eq!(parse_tun_helper_status(&format!("stopped v4 {}", hash)).unwrap(), (4, hash.clone()));
        assert_eq!(parse_tun_helper_status(&format!("running 123 v4 {}", hash)).unwrap(), (4, hash));
        assert_eq!(parse_tun_helper_status("stopped v1 legacy").unwrap(), (1, "legacy".into()));
        assert!(parse_tun_helper_status("kernel hash unavailable").is_none());
        assert!(parse_tun_helper_status("stopped v4 short").is_none());
        assert!(parse_tun_helper_status("running v4 123").is_none());
        assert!(parse_tun_helper_status("stopped v9 abc").is_none());
    }

    #[test]
    fn controller_secret_corruption_is_quarantined_and_replaced() {
        let dir = std::env::temp_dir().join(format!("vcm-secret-test-{}-{}", std::process::id(), now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("controller.secret");
        std::fs::write(&path, "broken").unwrap();
        let replacement = "ab".repeat(32);
        let saved = persist_controller_secret(&path, &replacement).unwrap();
        assert_eq!(saved, replacement);
        assert_eq!(valid_controller_secret(&path).as_deref(), Some(replacement.as_str()));
        assert!(std::fs::read_dir(&dir).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().contains("corrupt-")));
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn controller_secret_is_reused_when_valid() {
        let dir = std::env::temp_dir().join(format!("vcm-secret-reuse-{}-{}", std::process::id(), now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("controller.secret");
        let first = "cd".repeat(32);
        std::fs::write(&path, &first).unwrap();
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        assert_eq!(persist_controller_secret(&path, &"ef".repeat(32)).unwrap(), first);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn test_shared_with_state(state: Value) -> SharedState {
        Arc::new(Shared::new(state, vec![], RunState::default()))
    }

    #[test]
    fn poisoned_lock_recovers_and_reports_only_once() {
        // P0-002：后台线程持锁 panic 导致中毒后，lock_bg 必须拿回内部状态继续运行，且只上报一次
        let shared = test_shared_with_state(json!({"port": 47617}));
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _g = shared.lock().unwrap();
            panic!("模拟持有状态锁时 panic");
        }));
        assert!(caught.is_err(), "持锁 panic 应被捕获");
        assert!(shared.lock().is_err(), "持锁 panic 后锁应处于中毒状态");
        let reports = std::sync::atomic::AtomicUsize::new(0);
        let g = lock_bg_with(&shared, || { reports.fetch_add(1, std::sync::atomic::Ordering::SeqCst); });
        assert_eq!(g.state["port"], 47617);
        drop(g);
        let g2 = lock_bg_with(&shared, || { reports.fetch_add(1, std::sync::atomic::Ordering::SeqCst); });
        assert_eq!(g2.state["port"], 47617);
        drop(g2);
        assert_eq!(reports.load(std::sync::atomic::Ordering::SeqCst), 1, "同一进程内中毒上报只记一次");
        assert!(shared.lock().is_err(), "读锁不应把锁标记为健康（dispatch 仍 fail-closed）");
    }

    #[test]
    fn rotate_log_copy_truncate_backs_up_and_keeps_inode() {
        // P0-007：超限时先备份 .1 再截断，且必须保留 inode（root 常驻内核的 O_APPEND fd 才能继续写同一个 core.log）
        let dir = std::env::temp_dir().join(format!("vcm-rotate-{}-{}", std::process::id(), now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("core.log");
        std::fs::write(&path, vec![b'x'; 200]).unwrap();
        #[cfg(unix)]
        let ino_before = { use std::os::unix::fs::MetadataExt; std::fs::metadata(&path).unwrap().ino() };
        assert!(rotate_log_copy_truncate(&path, 100));
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
        #[cfg(unix)]
        { use std::os::unix::fs::MetadataExt; assert_eq!(std::fs::metadata(&path).unwrap().ino(), ino_before, "截断必须保留 inode"); }
        let mut backup = path.as_os_str().to_os_string();
        backup.push(".1");
        assert_eq!(std::fs::metadata(&backup).unwrap().len(), 200, "轮转前内容应备份到 .1");
        assert!(!rotate_log_copy_truncate(&path, 100), "未超限不应轮转");
        std::fs::write(&path, vec![b'y'; 101]).unwrap();
        assert!(rotate_log_copy_truncate(&path, 100));
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn commit_candidate_state_checks_expected_and_rolls_back_on_write_failure() {
        // P0-001：乐观并发提交：期望值过期不写盘不改内存；写盘失败回滚内存
        let dir = std::env::temp_dir().join(format!("vcm-commit-{}-{}", std::process::id(), now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.json");
        let shared = test_shared_with_state(json!({"port": 47617}));
        let before = json!({"port": 47617});
        let next = json!({"port": 47618});
        commit_candidate_state_at(&path, &shared, &before, next.clone()).unwrap();
        let committed = shared.lock().unwrap().state.clone();
        assert_eq!(committed, json!({"port": 47618, "stateRevision": 1}));
        let on_disk: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(on_disk, committed);
        // 期望值过期（其它命令已改过内存）：拒绝提交，不写盘、不改内存
        let disk_before = std::fs::read(&path).unwrap();
        let err = commit_candidate_state_at(&path, &shared, &before, json!({"port": 45619})).unwrap_err();
        assert!(err.contains("已被其他操作修改"), "{}", err);
        assert_eq!(shared.lock().unwrap().state, committed);
        assert_eq!(std::fs::read(&path).unwrap(), disk_before);
        // 写盘失败：返回明确错误并回滚内存，避免内存与磁盘长期不一致
        let blocked = dir.join("not-a-directory");
        std::fs::write(&blocked, "file").unwrap();
        let err = commit_candidate_state_at(&blocked.join("state.json"), &shared, &committed, json!({"port": 45620})).unwrap_err();
        assert!(err.contains("保存状态失败，操作未确认成功"), "{}", err);
        assert_eq!(shared.lock().unwrap().state, committed, "写盘失败必须回滚内存");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn concurrent_same_url_download_is_rejected_and_released_on_drop() {
        // P1-003：同一订阅链接并发刷新/导入互相感知，第二个直接冲突返回，前一个结束（含失败返回/panic）后自动释放
        let u = format!("https://example.invalid/sub-{}-{}", std::process::id(), now_ms());
        let g1 = SubDownloadGuard::acquire(&u, "该订阅的刷新").unwrap();
        let err = SubDownloadGuard::acquire(&u, "该订阅的刷新").err().unwrap();
        assert!(err.contains("正在进行中"), "{}", err);
        let other = format!("{}-other", u);
        let _g2 = SubDownloadGuard::acquire(&other, "该订阅的刷新").unwrap();
        drop(g1);
        let _g3 = SubDownloadGuard::acquire(&u, "该订阅的刷新").unwrap();
    }

    #[test]
    fn restore_state_at_restores_memory_and_disk_or_refuses_partial_restore() {
        // P0-003/P0-004：回滚必须同时恢复内存与 state.json；写盘失败且磁盘不是原快照时拒绝改内存并报错
        let dir = std::env::temp_dir().join(format!("vcm-restore-{}-{}", std::process::id(), now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.json");
        let previous = json!({"port": 47617, "mode": "rule"});
        let current = json!({"port": 47618, "mode": "rule"});
        let shared = test_shared_with_state(current);
        restore_state_at(&path, &shared, &previous).unwrap();
        let restored = json!({"port": 47617, "mode": "rule", "stateRevision": 1});
        assert_eq!(shared.lock().unwrap().state, restored);
        let on_disk: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(on_disk, restored);
        // 写盘失败（父路径是普通文件）且磁盘不是 previous：返回错误，内存保持现状
        let blocked = dir.join("not-a-dir");
        std::fs::write(&blocked, "file").unwrap();
        let before = shared.lock().unwrap().state.clone();
        let err = restore_state_at(&blocked.join("state.json"), &shared, &json!({"port": 1})).unwrap_err();
        assert!(err.contains("恢复状态写盘失败，磁盘状态也不是原快照"), "{}", err);
        assert_eq!(shared.lock().unwrap().state, before, "恢复失败不得半改内存");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_panic_diagnostics_records_both_logs_and_rotates_panic_log() {
        // P0-008：panic 诊断同时写 panic.log 与 error.log 的 [PANIC] 行；panic.log 超 1MB 轮转为 .1
        let dir = std::env::temp_dir().join(format!("vcm-panic-{}-{}", std::process::id(), now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        write_panic_diagnostics(&dir, "2026-12-26T00:00:00Z", "worker-a", "src/app.rs:1:1", "boom");
        write_panic_diagnostics(&dir, "2026-12-26T00:00:01Z", "worker-b", "src/app.rs:2:2", "boom2");
        let panic_log = std::fs::read_to_string(dir.join("panic.log")).unwrap();
        assert_eq!(panic_log.lines().filter(|l| l.contains("thread=worker-")).count(), 2);
        assert!(panic_log.contains("panic=boom") && panic_log.contains("panic=boom2"));
        let err_log = std::fs::read_to_string(dir.join("error.log")).unwrap();
        assert_eq!(err_log.lines().filter(|l| l.contains("[error] [PANIC]")).count(), 2);
        assert!(err_log.contains("thread=worker-a location=src/app.rs:1:1 boom"));
        // 超过 1MB 后旧 panic.log 轮转为 panic.log.1，新 panic.log 只含最新一条
        std::fs::write(dir.join("panic.log"), vec![b'x'; 1024 * 1024 + 10]).unwrap();
        write_panic_diagnostics(&dir, "2026-12-26T00:00:02Z", "worker-c", "src/app.rs:3:3", "after-rotate");
        assert_eq!(std::fs::metadata(dir.join("panic.log.1")).unwrap().len(), 1024 * 1024 + 10);
        let fresh = std::fs::read_to_string(dir.join("panic.log")).unwrap();
        assert_eq!(fresh.lines().count(), 1);
        assert!(fresh.contains("thread=worker-c") && fresh.contains("panic=after-rotate"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn catch_dispatch_panic_returns_error_and_rolls_back_state() {
        // P0-005：dispatch panic 不穿透到工作线程调用方，转成通道错误，并把 panic 前已改动的 state 恢复为调用前快照
        let dir = std::env::temp_dir().join(format!("vcm-bridge-{}-{}", std::process::id(), now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.json");
        let before = json!({"port": 47617, "mode": "rule"});
        crate::state_store::save_atomic(&path, &before).unwrap();
        let shared = test_shared_with_state(before.clone());
        let snapshot = shared.lock().unwrap().state.clone();
        let s_for_call = shared.clone();
        let err = catch_dispatch_panic(&shared, "settings", Some(&snapshot), &path, move || {
            lock_bg(&s_for_call).state["port"] = json!(9999);
            panic!("模拟 dispatch 内部 panic");
        }).unwrap_err();
        assert!(err.contains("通道 settings 内部线程异常（panic）：模拟 dispatch 内部 panic"), "{}", err);
        let rollback = json!({"port": 47617, "mode": "rule", "stateRevision": 1});
        assert_eq!(shared.lock().unwrap().state, rollback, "panic 前改动的内存状态必须回滚");
        let on_disk: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(on_disk, rollback, "回滚后的 state 必须写回磁盘");
        // 正常返回直接透传
        let ok = catch_dispatch_panic(&shared, "settings", Some(&snapshot), &path, || Ok(json!("ok"))).unwrap();
        assert_eq!(ok, json!("ok"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    static SUP_TEST_RUNS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static SUP_TEST_REPORTS: Mutex<Vec<String>> = Mutex::new(Vec::new());
    fn sup_test_report(_s: &SharedState, line: &str) {
        SUP_TEST_REPORTS.lock().unwrap_or_else(|e| e.into_inner()).push(line.to_string());
    }
    fn sup_test_body(s: SharedState) {
        let n = SUP_TEST_RUNS.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        if n == 1 { panic!("supervised 测试 panic"); }
        s.lock_runtime().quitting = true;
    }
    #[test]
    fn supervised_thread_restarts_after_panic_and_stops_when_quitting() {
        // P0-005：监督线程在 body panic 后写 error 级上报并自动重启；quitting 后不再重启
        use std::sync::atomic::Ordering;
        SUP_TEST_RUNS.store(0, Ordering::SeqCst);
        SUP_TEST_REPORTS.lock().unwrap_or_else(|e| e.into_inner()).clear();
        let shared = test_shared_with_state(json!({"port": 47617}));
        spawn_supervised_with(&shared, "test-supervised", sup_test_body, 0, sup_test_report);
        let deadline = Instant::now() + Duration::from_secs(5);
        while SUP_TEST_RUNS.load(Ordering::SeqCst) < 2 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(SUP_TEST_RUNS.load(Ordering::SeqCst), 2, "panic 后应自动重启一次（第 2 次运行置 quitting）");
        let reports = SUP_TEST_REPORTS.lock().unwrap_or_else(|e| e.into_inner()).clone();
        assert!(reports.len() == 1, "只应上报一次异常：{:?}", reports);
        let line = &reports[0];
        assert!(line.contains("level=error") && line.contains("test-supervised") && line.contains("panic：supervised 测试 panic")
            && line.contains("0 秒后自动重启（第 1 次）"), "{}", line);
        std::thread::sleep(Duration::from_millis(80));
        assert!(shared.lock().unwrap().runtime.quitting, "quitting 后监督线程应退出");
        assert_eq!(SUP_TEST_RUNS.load(Ordering::SeqCst), 2, "退出中不得再重启");
    }

    #[test]
    fn mutating_channels_are_classified_and_serialized() {
        // P0-001/P0-003：写命令全局串行（第二个立即冲突返回），读命令不受锁影响
        for ch in ["toggle", "toggle-force", "tun", "settings", "import-sub", "refresh-sub", "delete-sub", "switch-sub", "save-kernel-config", "select-node"] {
            assert!(is_mutating_channel(ch), "{} 应归类为写命令", ch);
        }
        for ch in ["state", "logs", "proxies", "delay", "speedtest", "proxy-info", "version", "node-detail", "rules-info", "network-info"] {
            assert!(!is_mutating_channel(ch), "{} 应归类为只读命令", ch);
        }
        // 系统代理与 TUN 独立：两开关可同时持有；其他写命令与开关互斥
        let a = MutateOpGuard::acquire("toggle").unwrap();
        let b = MutateOpGuard::acquire("tun").unwrap();
        let err = MutateOpGuard::acquire("settings").err().unwrap();
        assert!(err.contains("另一个写操作正在进行中"), "{}", err);
        drop(a); drop(b);
        let _c = MutateOpGuard::acquire("settings").unwrap();
    }

    #[test]
    fn background_persist_uses_fresh_snapshot_under_save_lock() {
        // P0-003：后台落盘不能「先克隆快照再放锁」：与并发提交竞争时旧快照后写会把新状态从磁盘覆盖掉；
        // 现在在 STATE_SAVE_LOCK 内重新取最新内存快照，磁盘最终必须等于最新内存状态。
        let dir = std::env::temp_dir().join(format!("vcm-persist-{}-{}", std::process::id(), now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.json");
        let shared = test_shared_with_state(json!({"port": 47617}));
        let sh = {
            let mut g = lock_bg(&shared);
            g.state["port"] = json!(47618);
            g
        };
        let s2 = shared.clone();
        let p2 = path.clone();
        let commit = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let expected = lock_bg(&s2).state.clone();
                let mut next = expected.clone();
                next["port"] = json!(45619);
                match commit_candidate_state_at(&p2, &s2, &expected, next) {
                    Ok(()) => return true,
                    Err(_) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(1)),
                    Err(_) => return false,
                }
            }
        });
        persist_after_unlock_at(&path, &shared, sh, "test-background-persist");
        assert!(commit.join().unwrap(), "并发提交应在 persist 释放 Shared 锁后成功");
        let on_disk: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let memory = shared.lock().unwrap().state.clone();
        assert_eq!(on_disk["port"], 45619, "后台落盘不得用旧快照覆盖并发提交的新状态");
        assert_eq!(state_revision_of(&on_disk), 2, "persist 一次 + 提交一次");
        assert_eq!(on_disk, memory, "落盘结果必须与最新内存状态一致");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn state_revision_increments_on_candidate_restore_and_background_writes() {
        // P0-003：stateRevision 单调递增并随同一次原子写落盘；回滚恢复也不倒退
        let dir = std::env::temp_dir().join(format!("vcm-rev-{}-{}", std::process::id(), now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.json");
        let mut legacy = default_state();
        migrate_state(&mut legacy);
        assert_eq!(state_revision_of(&legacy), 0, "旧状态迁移后 stateRevision 补 0");
        let shared = test_shared_with_state(legacy);
        let before = shared.lock().unwrap().state.clone();
        commit_candidate_state_at(&path, &shared, &before, json!({"port": 47618})).unwrap();
        let s1 = shared.lock().unwrap().state.clone();
        assert_eq!(state_revision_of(&s1), 1);
        let disk1: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(disk1, s1, "stateRevision 与状态同一次原子写落盘");
        let sh = lock_bg(&shared);
        persist_after_unlock_at(&path, &shared, sh, "test-rev");
        let s2 = shared.lock().unwrap().state.clone();
        assert_eq!(state_revision_of(&s2), 2);
        assert_eq!(s2["port"], 47618);
        let disk2: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(disk2, s2);
        restore_state_at(&path, &shared, &before).unwrap();
        let s3 = shared.lock().unwrap().state.clone();
        assert_eq!(state_revision_of(&s3), 3);
        assert_eq!(s3["port"], before["port"]);
        let disk3: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(disk3, s3);
        let _ = std::fs::remove_dir_all(&dir);
    }


    #[test]
    fn stale_core_pid_match_only_accepts_own_mihomo() {
        // P0-006：PID 复用或外部 mihomo（Clash Verge / V1）不得被当成自己的残留内核回收
        // 正例须与真实启动一致：内核以 `-d <数据目录>/mihomo` 启动（数据目录改名后仍为 VueClashMimoV1）
        assert!(is_own_core_cmdline("/Users/x/Library/Application Support/VueClashMimoV1/mihomo/mihomo-darwin-arm64 -d /Users/x/Library/Application Support/VueClashMimoV1/mihomo"));
        assert!(is_own_core_cmdline("/Library/PrivilegedHelperTools/com.guoyuan.vueclashmimo.gptv1.kernel -d /Users/x/Library/Application Support/VueClashMimoV1/mihomo"));
        assert!(!is_own_core_cmdline("/Users/x/Library/Application Support/VueClashMimoV1/mihomo -d /Users/x/App/v2"));
        assert!(!is_own_core_cmdline("/Applications/Clash Verge.app/Contents/MacOS/verge-mihomo -d /tmp/cv"));
        assert!(!is_own_core_cmdline("/Users/x/.config/VueClashMimo/mihomo -d /Users/x/.config/VueClashMimo"));
        assert!(!is_own_core_cmdline("/usr/bin/other-process"));
    }


    #[test]
    fn write_request_replay_is_deduplicated_and_inflight_duplicate_is_rejected() {
        // P1-001: same requestId runs once; replay returns same result; in-flight duplicate is rejected;
        // invalid requestId is refused without executing; failures are replayed too.
        let rid = format!("req-test-{}-{}", std::process::id(), now_ms());
        let runs = std::sync::atomic::AtomicUsize::new(0);
        let first = execute_write_request("settings", Some(&rid), || {
            runs.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(json!({"saved": true}))
        }).unwrap();
        assert_eq!(first, json!({"saved": true}));
        assert_eq!(runs.load(std::sync::atomic::Ordering::SeqCst), 1);
        let replay = execute_write_request("settings", Some(&rid), || {
            runs.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(json!("second"))
        }).unwrap();
        assert_eq!(replay, first);
        assert_eq!(runs.load(std::sync::atomic::Ordering::SeqCst), 1, "same requestId must not run twice");
        let inflight_id = format!("{}-inflight", rid);
        assert!(matches!(claim_write_request(&inflight_id), WriteRequestClaim::New));
        let dup = execute_write_request("settings", Some(&inflight_id), || {
            runs.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(json!("dup"))
        }).unwrap_err();
        assert!(dup.contains("仍在处理中"), "{}", dup);
        finish_write_request(&inflight_id, Ok(json!("done")));
        let other = format!("{}-other", rid);
        assert_eq!(execute_write_request("settings", Some(&other), || Ok(json!("other"))).unwrap(), json!("other"));
        let bad = execute_write_request("settings", Some("bad id with space"), || panic!("must not run")).unwrap_err();
        assert!(bad.contains("格式不对"), "{}", bad);
        let fail_id = format!("{}-fail", rid);
        let err = execute_write_request("settings", Some(&fail_id), || Err("已保存但提示错误".to_string())).unwrap_err();
        assert_eq!(err, "已保存但提示错误");
        let err2 = execute_write_request("settings", Some(&fail_id), || Ok(json!("should-not-run"))).unwrap_err();
        assert_eq!(err2, "已保存但提示错误");
    }

    #[test]
    fn tx_records_commit_abort_failure_compensation_and_trim() {
        let dir = std::env::temp_dir().join(format!("vcm-tx-{}-{}", std::process::id(), now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("transactions.json");
        let shared = test_shared_with_state(json!({"port": 47617, "tun": false}));
        // 未显式收尾的 TxRun 落盘为 aborted（未完成，启动需恢复）
        {
            let mut tx = tx_begin_at(&path, "settings", &shared);
            tx.step("提交候选设置", true, "ok");
        }
        // 正常提交
        {
            let mut tx = tx_begin_at(&path, "settings", &shared);
            tx.step("热重载", true, "");
            tx.commit();
        }
        // 失败且补偿不完整 → rollback_incomplete，未完成状态必须保留
        {
            let mut tx = tx_begin_at(&path, "settings", &shared);
            tx.step("写入", false, "denied");
            tx.fail("写入", "boom", vec![TxStep { name: "回滚".into(), ok: false, note: "io".into() }], false);
        }
        // 逆序补偿：先执行的补偿动作最后运行
        let order = std::cell::RefCell::new(Vec::<&str>::new());
        let (steps, all_ok) = run_tx_compensation(vec![
            ("first", Box::new(|| { order.borrow_mut().push("first"); Ok(()) })),
            ("second", Box::new(|| { order.borrow_mut().push("second"); Err("nope".into()) })),
            ("third", Box::new(|| { order.borrow_mut().push("third"); Ok(()) })),
        ]);
        assert!(!all_ok);
        assert_eq!(&*order.borrow(), &["third", "second", "first"]);
        assert_eq!(steps.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), vec!["third", "second", "first"]);
        assert!(steps[0].ok && !steps[1].ok && steps[2].ok);
        // 大量已完成记录触发裁剪，未完成记录永远保留
        for _ in 0..(TX_KEEP_MAX + 12) {
            let mut tx = tx_begin_at(&path, "settings", &shared);
            tx.commit();
        }
        let rs = tx_load_at(&path);
        assert!(rs.len() <= TX_KEEP_MAX, "len={}", rs.len());
        assert!(rs.iter().any(|r| r.status == "aborted"), "pending aborted must survive trim");
        assert!(rs.iter().any(|r| r.status == "rollback_incomplete"));
        assert!(rs.iter().any(|r| r.status == "committed"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tx_recovery_clears_settings_when_core_stopped_and_keeps_unknown_failed() {
        let dir = std::env::temp_dir().join(format!("vcm-txrec-{}-{}", std::process::id(), now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("transactions.json");
        let shared = test_shared_with_state(json!({"port": 47617, "tun": false}));
        {
            let mut tx = tx_begin_at(&path, "settings", &shared);
            tx.step("保存", true, "");
        }
        // 未知事务类型必须失败保留，不得伪装恢复成功
        {
            let mut tx = tx_begin_at(&path, "unknown-op", &shared);
            tx.step("x", true, "");
        }
        let out = recover_pending_transactions_at(&path, &shared);
        assert_eq!(out.get("recovered").and_then(|v| v.as_array()).map(|a| a.len()), Some(1), "{}", out);
        assert_eq!(out.get("failed").and_then(|v| v.as_array()).map(|a| a.len()), Some(1), "{}", out);
        assert_eq!(out.get("pending").and_then(|v| v.as_u64()), Some(1), "{}", out);
        let rs = tx_load_at(&path);
        assert!(rs.iter().any(|r| r.op == "settings" && r.status == "recovered"));
        assert!(rs.iter().any(|r| r.op == "unknown-op" && r.status == "recovery_failed"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn diagnostics_redaction_helpers_hide_secrets_and_sudoers_requires_minimal_rule() {
        let raw = "访问 https://example.com/private/path?token=abc123 与 http://user:pass@host.test/x 邮箱 alice.bob@example.com Bearer eyJhbGciOi.xyz password: pw99 secret=topsecret2";
        let out = redact_sensitive_text(raw);
        for leak in ["/private/path", "abc123", "user:pass", "alice.bob@example.com", "eyJhbGciOi.xyz", "pw99", "topsecret2", "/x"] {
            assert!(!out.contains(leak), "redaction leaked {} in {}", leak, out);
        }
        assert!(out.contains("https://example.com/<redacted>"), "{}", out);
        assert!(out.contains("http://host.test/<redacted>"), "{}", out);
        assert!(out.contains("<email>"), "{}", out);
        let state = json!({
            "port": 47617, "mode": "rule", "tun": false, "stateRevision": 3,
            "globalScript": "console.log('secret-script')", "globalMerge": "x: 1",
            "subscriptions": [{"id": "s1", "name": "n", "url": "https://sub.example.com/link?token=zzz", "raw": "proxies: []"}],
        });
        let sanitized = sanitize_diagnostics_state(&state);
        let text = sanitized.to_string();
        assert!(!text.contains("sub.example.com/link"), "{}", text);
        assert!(!text.contains("secret-script"), "{}", text);
        assert!(sanitized.get("subscriptions").and_then(|v| v.as_array()).map(|a| a.len()) == Some(1));
        assert_eq!(sanitized.pointer("/counts/globalScriptChars").and_then(|v| v.as_u64()), Some(28));
        let helper = "/Library/PrivilegedHelperTools/com.guoyuan.vueclashmimo.gptv1.helper";
        assert!(sudoers_rule_ok(&format!("root ALL=(ALL) NOPASSWD: {} start, {} stop, {} status\n", helper, helper, helper), helper));
        assert!(!sudoers_rule_ok(&format!("root ALL=(ALL) NOPASSWD: {} *\n", helper), helper));
        assert!(!sudoers_rule_ok(&format!("root ALL=(ALL) NOPASSWD: {} start, /bin/sh\n", helper), helper));
        // v5 安装脚本实际写入两行：Defaults!<helper> 环境收紧 + 用户名 NOPASSWD 三条命令；
        // 旧写法遇到 Defaults 行（无 NOPASSWD:）直接 return false，真机合法 v5 安装也被判最小权限不通过
        let v5 = format!("Defaults!{} env_reset, !setenv, secure_path=\"/usr/bin:/bin:/usr/sbin:/sbin\"\nwheel ALL=(root) NOPASSWD: {} start, {} stop, {} status\n", helper, helper, helper, helper);
        assert!(sudoers_rule_ok(&v5, helper), "v5 两行 sudoers 必须判合法");
        assert!(!sudoers_rule_ok(&format!("Defaults!ALL env_reset\nwheel ALL=(root) NOPASSWD: {} start, {} stop, {} status\n", helper, helper, helper), helper), "Defaults!ALL 不是最小权限");
        assert!(!sudoers_rule_ok(&format!("Defaults!{} env_reset, !authenticate\nwheel ALL=(root) NOPASSWD: {} start, {} stop, {} status\n", helper, helper, helper, helper), helper), "未白名单的 Defaults 选项必须拒绝");
        assert!(!sudoers_rule_ok("", helper), "空内容仍不通过");
        let cap = global_script_capability();
        assert_eq!(cap.get("supported").and_then(|v| v.as_bool()), Some(false));
        assert_eq!(cap.get("applied").and_then(|v| v.as_bool()), Some(false));
    }

    #[test]
    fn migrate_state_keeps_explicit_mode_and_sets_rule_default_flag() {
        let mut global = json!({"mode": "global"});
        migrate_state(&mut global);
        assert_eq!(global["mode"], "global", "旧状态已明确选择 global，升级首启不得强改 rule");
        assert_eq!(global["ruleDefaultApplied"], true);
        let mut direct = json!({"mode": "direct"});
        migrate_state(&mut direct);
        assert_eq!(direct["mode"], "direct");
        let mut bogus = json!({"mode": "bogus"});
        migrate_state(&mut bogus);
        assert_eq!(bogus["mode"], "rule");
        let mut missing = json!({});
        migrate_state(&mut missing);
        assert_eq!(missing["mode"], "rule");
        assert_eq!(missing["ruleDefaultApplied"], true);
    }

    #[test]
    fn append_log_line_writes_whole_lines_under_concurrency() {
        // 并发写同一条日志文件：每条日志必须完整独立成行（旧写法 writeln! 拆多次 write 会交错拼行）
        let dir = std::env::temp_dir().join(format!("vcm-log-{}-{}", std::process::id(), now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("error.log");
        let mut handles = Vec::new();
        for t in 0..8u32 {
            let p = path.clone();
            handles.push(std::thread::spawn(move || {
                for i in 0..40u32 { append_log_line(&p, &format!("thread-{} line-{} 中文内容", t, i)); }
            }));
        }
        for h in handles { h.join().unwrap(); }
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 320, "320 条日志必须正好 320 行，不能拼接或截断");
        assert!(lines.iter().all(|l| l.starts_with("thread-") && l.ends_with(" 中文内容")), "存在交错损坏行：{:?}", lines.iter().find(|l| !l.starts_with("thread-") || !l.ends_with(" 中文内容")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 真机验收（默认 #[ignore]，需在有 macOS 桌面/真实网络服务的机器上运行）：
    /// 在真实数据目录与真实系统网络服务上调用 dispatch，验证「系统代理 / TUN 开启」在检测到
    /// 其他代理软件（如 Clash Verge）占用时被保护性拒绝；**绝不改写**其他软件写好的 Wi-Fi 代理设置。
    /// 运行：cargo test --offline real_machine_acceptance -- --ignored --nocapture
    #[test]
    #[ignore = "真机验收：读取真实 state.json 与 macOS 网络服务，不修改任何系统代理/TUN 设置"]
    fn real_machine_acceptance_other_proxy_occupancy_is_guarded() {
        let raw = std::fs::read_to_string(state_file()).expect("真实 state.json 必须存在");
        let state: Value = serde_json::from_str(&raw).expect("state.json 必须是合法 JSON");
        let port = state.get("port").and_then(|v| v.as_u64()).unwrap_or(47617);
        let shared = test_shared_with_state(state);
        let svc = active_service_name_fresh().expect("必须能识别主用网络服务");
        let before = service_proxy_state_raw(&svc);
        let live_before = other_live_proxies(&json!([before.clone()]), port);
        println!("[真机验收] 主用服务={} 配置端口={} 其他活着代理占用={:?}", svc, port, live_before);
        println!("[真机验收] 操作前 {} 系统代理={}", svc, before);

        // 只有确实存在其他代理软件占用时，本用例才覆盖“保护性拒绝”场景
        if !live_before.is_empty() {
            let st = dispatch(&shared, "state", &Value::Null).expect("state 只读");
            let owner = st.get("systemProxyOwner").and_then(|v| v.as_str()).unwrap_or("");
            let other = st.get("systemProxyOther").and_then(|v| v.as_str()).unwrap_or("");
            println!("[真机验收] state.systemProxyOwner={} other={}", owner, other);
            assert_eq!(owner, "other", "应识别 Wi-Fi 系统代理归属其他代理软件");
            assert!(other.contains("7897") || other.contains(':'), "other 描述应含对方端口：{}", other);

            let r_toggle = dispatch(&shared, "toggle", &json!(true));
            println!("[真机验收] toggle(true) => {:?}", r_toggle);
            let e1 = r_toggle.expect_err("其他代理软件占用系统代理时必须拒绝打开");
            assert!(e1.contains("其他代理软件"), "错误应指出其他代理软件占用：{}", e1);
            assert!(e1.contains("未改动任何系统代理设置") || e1.contains("未改动"), "错误应说明未改动系统代理：{}", e1);

            let r_tun = dispatch(&shared, "tun", &json!(true));
            println!("[真机验收] tun(true) => {:?}", r_tun);
            let e2 = r_tun.expect_err("其他代理软件占用时开启 TUN 必须拒绝");
            assert!(e2.contains("其他代理软件"), "错误应指出其他代理软件占用：{}", e2);
            assert!(e2.contains("未改动 TUN") || e2.contains("未改动"), "错误应说明未改动 TUN：{}", e2);

            let after = service_proxy_state_raw(&svc);
            println!("[真机验收] 操作后 {} 系统代理={}", svc, after);
            assert_eq!(after, before, "保护性拒绝后 {} 的系统代理设置必须与操作前完全一致", svc);
        } else {
            println!("[真机验收] 当前没有其他代理软件占用 {} 系统代理，未进入互斥拒绝场景（不执行 toggle/tun，避免改动系统代理）", svc);
        }

        // 只读诊断通道真机冒烟（不写系统设置；export-diagnostics 只写数据目录）
        let link = dispatch(&shared, "link-diag", &Value::Null).expect("link-diag 只读应返回");
        println!("[真机验收] link-diag => {}", serde_json::to_string(&link).unwrap_or_default());
        let helper = dispatch(&shared, "helper-integrity", &Value::Null).expect("helper-integrity");
        println!("[真机验收] helper-integrity => {}", serde_json::to_string(&helper).unwrap_or_default());
        let gs = dispatch(&shared, "global-script-status", &Value::Null).expect("global-script-status");
        println!("[真机验收] global-script-status => {}", serde_json::to_string(&gs).unwrap_or_default());
        let txs = dispatch(&shared, "tx-status", &Value::Null).expect("tx-status");
        println!("[真机验收] tx-status => pendingCount={} recent={}", txs.get("pendingCount").and_then(|v| v.as_u64()).unwrap_or(0),
            txs.get("recent").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0));
        let diag = dispatch(&shared, "diagnostics", &Value::Null).expect("diagnostics");
        let diag_text = diag.to_string();
        assert!(!diag_text.contains("\"raw\""), "诊断包不得含订阅 raw");
        println!("[真机验收] diagnostics bytes={} 顶层键={:?}", diag_text.len(),
            diag.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()).unwrap_or_default());
        let exp = dispatch(&shared, "export-diagnostics", &Value::Null).expect("export-diagnostics");
        println!("[真机验收] export-diagnostics => {}", serde_json::to_string(&exp).unwrap_or_default());

        let final_proxy = service_proxy_state_raw(&svc);
        assert_eq!(final_proxy, before, "整轮只读诊断后 {} 系统代理必须保持原样", svc);
    }

    #[test]
    fn helper_integrity_flags_match_real_field_semantics() {
        let ok_file = json!({"exists": true, "isFile": true, "isSymlink": false, "rootOwned": true,
            "groupOrOtherWritable": false, "worldWritable": false});
        // 正常 v5：已安装、干净、安全、无待升级原因
        let (installed, hc, kc, hs, ks, reasons) = helper_integrity_flags(&ok_file, &ok_file, Some(5), true, true);
        assert!(installed && hc && kc && hs && ks && reasons.is_empty(), "{:?}", reasons);
        // 真机验收场景：文件存在但 sudo 读不到版本（旧 v1/sudoers 不匹配）、内核哈希不一致、sudoers 非最小权限
        let (installed, _, _, _, _, reasons) = helper_integrity_flags(&ok_file, &ok_file, None, false, false);
        assert!(installed, "文件存在时必须报已安装并给升级原因");
        assert_eq!(reasons.len(), 3, "{:?}", reasons);
        assert!(reasons.iter().any(|r| r.contains("sudoers")) && reasons.iter().any(|r| r.contains("SHA-256")));
        // 仅旧版本号
        let (_, _, _, _, _, reasons) = helper_integrity_flags(&ok_file, &ok_file, Some(1), true, true);
        assert!(reasons.iter().any(|r| r.contains("不是 v5")), "{:?}", reasons);
        // 未安装：不报升级
        let missing = json!({"exists": false, "isFile": false, "isSymlink": false, "rootOwned": false,
            "groupOrOtherWritable": false, "worldWritable": false});
        let (installed, hc, kc, hs, ks, reasons) = helper_integrity_flags(&missing, &missing, None, false, true);
        assert!(!installed && !hc && !kc && !hs && !ks && reasons.is_empty(), "{:?}", reasons);
        // 异常文件：symlink / 非 root / 组或其他可写
        let bad = json!({"exists": true, "isFile": false, "isSymlink": true, "rootOwned": false,
            "groupOrOtherWritable": true, "worldWritable": true});
        let (installed, hc, kc, hs, ks, reasons) = helper_integrity_flags(&bad, &ok_file, Some(5), true, true);
        assert!(installed && !hc && kc && !hs && ks, "helper 异常、kernel 正常应分别判定");
        assert!(reasons.iter().any(|r| r.contains("属主")), "{:?}", reasons);
    }

    #[test]
    fn builtin_proxy_names_excluded_from_switch_candidates() {
        for n in ["DIRECT", "REJECT", "REJECT-DROP", "PASS", "PASS-RULE", "COMPATIBLE", "GLOBAL", "PROXY"] {
            assert!(is_builtin_proxy_name(n), "内置项 {} 必须被排除", n);
        }
        for n in ["[Ghepler] 美国洛杉矶2", "🇭🇰香港精品3", "COMPATIBLE-US", "PROXY-2"] {
            assert!(!is_builtin_proxy_name(n), "真实节点 {} 不应被误排除", n);
        }
    }

    #[test]
    fn quota_403_line_detection_and_pid_restart_classification() {
        let line = "time=\"2026-12-30T20:17:01.634338000+08:00\" level=warning msg=\"[TCP] dial PROXY (match DomainSuffix/ip-api.com) 127.0.0.1:58909 --> ip-api.com:80 error: can not connect remote err code: 403\"";
        assert!(is_quota_exhausted_line(line));
        assert!(is_quota_exhausted_line("[TCP] dial PROXY ... 失败：流量已用尽"));
        assert!(!is_quota_exhausted_line("time=\"...\" level=warning msg=\"[TCP] dial PROXY ... timeout\""));
        assert!(!is_quota_exhausted_line("HTTP 403 from target website"), "目标站 403 不是上游配额 403");
        assert!(same_core_pid_after_ensure(37135, 37135));
        assert!(!same_core_pid_after_ensure(0, 37135));
        assert!(!same_core_pid_after_ensure(37135, 38899));
    }

    #[test]
    fn quota_exhausted_detected_from_real_provider_signals() {
        // 真机 2026-12-30 20:48：服务商只下发占位节点 [Ghepler] 流量已用完（server 127.0.0.1:1）
        let proxies = vec![json!({"name": "[Ghepler] 流量已用完", "type": "http", "server": "127.0.0.1", "port": 1})];
        let usage = json!({"upload": 0.0, "downloadBytes": 322655564960.0, "used": 322655564960.0,
            "total": 322122547200.0, "remaining": 0.0, "expireAt": 0});
        let (ex, notice) = quota_state_from_sub(&proxies, &usage, 1798634886);
        assert!(ex);
        assert!(notice.contains("流量已用尽"), "{}", notice);
        // 正常订阅：真实节点 + 有余量
        let ok_proxies = vec![json!({"name": "[Ghepler] 美国洛杉矶2"}), json!({"name": "🇭🇰香港精品3"})];
        let ok_usage = json!({"used": 50.0, "total": 100.0, "expireAt": 1893456000});
        let (ex, notice) = quota_state_from_sub(&ok_proxies, &ok_usage, 1798634886);
        assert!(!ex && notice.is_empty(), "{}", notice);
        // 有余量但服务商只发占位节点
        let (ex, _) = quota_state_from_sub(&proxies, &json!({"used": 1.0, "total": 100.0}), 1798634886);
        assert!(ex);
        // 用量达标但节点名仍正常（用量快照）
        let (ex, notice) = quota_state_from_sub(&ok_proxies, &usage, 1798634886);
        assert!(ex && notice.contains("已用"), "{}", notice);
        // 已到期
        let (ex, notice) = quota_state_from_sub(&ok_proxies, &json!({"used": 1.0, "total": 100.0, "expireAt": 1700000000}), 1798634886);
        assert!(ex && notice.contains("到期"), "{}", notice);
        for n in ["[Ghepler] 流量已用完", "套餐已到期", "Traffic expired", "流量用尽"] {
            assert!(is_quota_placeholder_name(n), "{} 应识别为占位/配额标记", n);
        }
        for n in ["[Ghepler] 美国洛杉矶2", "🇭🇰香港精品3", "剩余流量包节点"] {
            assert!(!is_quota_placeholder_name(n), "{} 是真实节点名，不应误判", n);
        }
    }

}
