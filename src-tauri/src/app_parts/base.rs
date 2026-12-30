// Shared 领域拆锁（2026-12-27）：原单一 Mutex<Shared> 拆为四把领域锁。
// 锁序固定 data -> runtime -> stats -> ui，跨域操作 lock_bg 按此序全锁（原子性不变）；
// 单域热路径用 lock_data/lock_runtime/lock_stats/lock_ui 只锁一域，不再互相阻塞。
pub struct DataDomain {
    state: Value,
    recovered_from: Vec<String>,
    last_unsupported_key: String,
}
pub struct RuntimeDomain {
    core: Option<Child>,
    core_pid: u32,
    core_started_at: i64,
    run: RunState,
    quitting: bool,
    proxy_lease: Option<ProxyLease>,
    // 接管前终端注入签名行（文件名, 整行）：关系统代理/退出时先清本软件注入、再还原这些行；
    // 还原后保留记录，二次清除时豁免这些行，绝不把刚还原的接管前配置又删掉。
    terminal_previous: Vec<(String, String)>,
    proxy_busy: u32,
    tun_learn_deadline: i64,
    config_fingerprint: u64,
    core_log_offset: u64,
    restart_fails: u32,
    restart_next_at: i64,
}
pub struct StatsDomain {
    last_totals: (u64, u64, i64),
    speed: Value,
    last_proxy_speed: Option<Value>,
    traffic: Option<Value>,
    traffic_dirty: bool,
    traffic_saved_at: i64,
    traffic_prev: HashMap<String, (u64, u64, i64)>,
    node_switch_at: i64,
    node_switching: bool,
    quota_403_at: i64,
    quota_exhausted: bool,
}
pub struct UiDomain {
    logs: Vec<Value>,
    poll_fail_logged: bool,
    last_callback_alert_at: i64,
    log_write_count: u64,
    app: Option<AppHandle>,
    net_cache: Option<(i64, Value)>,
    proxy_cache: Option<(i64, Value)>,
    last_error_log_key: String,
    last_error_log_at: i64,
    log_seq: u64,               // 日志推送序号（前端去重/排序）
    log_pending: Vec<Value>,    // 待推送批次（500ms 合并，错误/警告立即推）
    log_last_emit_ms: i64,
    pending_focus: bool,
}
pub struct Shared {
    data: Mutex<DataDomain>,
    runtime: Mutex<RuntimeDomain>,
    stats: Mutex<StatsDomain>,
    ui: Mutex<UiDomain>,
}
pub type SharedState = Arc<Shared>;
/// 跨域全锁 guard：Deref 到 DataDomain（sh.state），其余域 sh.runtime/sh.stats/sh.ui。
pub struct SharedGuard<'a> {
    data: std::sync::MutexGuard<'a, DataDomain>,
    runtime: std::sync::MutexGuard<'a, RuntimeDomain>,
    stats: std::sync::MutexGuard<'a, StatsDomain>,
    ui: std::sync::MutexGuard<'a, UiDomain>,
}
impl std::ops::Deref for SharedGuard<'_> {
    type Target = DataDomain;
    fn deref(&self) -> &DataDomain { &self.data }
}
impl std::ops::DerefMut for SharedGuard<'_> {
    fn deref_mut(&mut self) -> &mut DataDomain { &mut self.data }
}
impl Shared {
    fn new(state: Value, recovered_from: Vec<String>, run: RunState) -> Self {
        Self {
            data: Mutex::new(DataDomain { state, recovered_from, last_unsupported_key: String::new() }),
            runtime: Mutex::new(RuntimeDomain { core: None, core_pid: 0, core_started_at: 0, run, quitting: false, proxy_lease: None, terminal_previous: Vec::new(), proxy_busy: 0, tun_learn_deadline: 0, config_fingerprint: 0, core_log_offset: u64::MAX, restart_fails: 0, restart_next_at: 0 }),
            stats: Mutex::new(StatsDomain { last_totals: (0, 0, 0), speed: json!({}), last_proxy_speed: None, traffic: None, traffic_dirty: false, traffic_saved_at: 0, traffic_prev: HashMap::new(), node_switch_at: 0, node_switching: false, quota_403_at: 0, quota_exhausted: false }),
            ui: Mutex::new(UiDomain { logs: Vec::new(), poll_fail_logged: false, last_callback_alert_at: 0, log_write_count: 0, app: None, net_cache: None, proxy_cache: None, last_error_log_key: String::new(), last_error_log_at: 0, log_seq: 0, log_pending: Vec::new(), log_last_emit_ms: 0, pending_focus: false }),
        }
    }
    /// fail-closed 全锁：任一域中毒返回 Err（dispatch 用）。
    fn lock(&self) -> Result<SharedGuard<'_>, ()> {
        Ok(SharedGuard {
            data: self.data.lock().map_err(|_| ())?,
            runtime: self.runtime.lock().map_err(|_| ())?,
            stats: self.stats.lock().map_err(|_| ())?,
            ui: self.ui.lock().map_err(|_| ())?,
        })
    }
    /// 后台恢复全锁：中毒域取回内部数据，返回是否曾中毒。
    fn lock_recover(&self) -> (SharedGuard<'_>, bool) {
        let mut poisoned = false;
        macro_rules! rec { ($m:expr) => { match $m.lock() { Ok(g) => g, Err(p) => { poisoned = true; p.into_inner() } } } }
        let guard = SharedGuard { data: rec!(self.data), runtime: rec!(self.runtime), stats: rec!(self.stats), ui: rec!(self.ui) };
        (guard, poisoned)
    }
    fn lock_data(&self) -> std::sync::MutexGuard<'_, DataDomain> { self.data.lock().unwrap_or_else(|p| p.into_inner()) }
    fn lock_runtime(&self) -> std::sync::MutexGuard<'_, RuntimeDomain> { self.runtime.lock().unwrap_or_else(|p| p.into_inner()) }
    fn lock_stats(&self) -> std::sync::MutexGuard<'_, StatsDomain> { self.stats.lock().unwrap_or_else(|p| p.into_inner()) }
    fn lock_ui(&self) -> std::sync::MutexGuard<'_, UiDomain> { self.ui.lock().unwrap_or_else(|p| p.into_inner()) }
}

// 系统代理租约（2026-12-25）：V2 自己的写入记录，不是系统级所有权标记。
// 记录实际写入的网络服务、host/port、代次号以及成功写入的协议；关闭/让出前仍以当前系统读回值为准，
// 只处理租约服务里仍指向本软件端口的协议，绝不误伤后来被 Clash Verge 改为 7897 的值。
#[derive(Clone, Debug, PartialEq)]
struct ProxyLease {
    service: String,
    host: String,
    port: u16,
    generation: u64,
    web: bool,
    secure: bool,
    socks: bool,
    // 接管前该服务的系统代理原值（service_proxy_state_raw 的 web/secure/socks）与 bypass 域名：
    // 关系统代理/退出程序时还原接管前状态（只还原仍指向本软件的项；接管前是本机死端口则只关闭、不还原死端口）。
    // 启动时从残留重建的租约无此快照（Null/空），关闭时只关闭本软件项。
    previous: Value,
    previous_bypass: Vec<String>,
}
impl ProxyLease {
    fn has(&self, kind: &str) -> bool {
        match kind { "web" => self.web, "secure" => self.secure, "socks" => self.socks, _ => false }
    }
    fn from_state(service: String, host: String, port: u16, generation: u64, st: &Value) -> Self {
        let ours = |k: &str| st.get(k).map(|x| !x.is_null() && is_ours(x, port as u64)).unwrap_or(false);
        Self { service, host, port, generation, web: ours("web"), secure: ours("secure"), socks: ours("socks"), previous: Value::Null, previous_bypass: Vec::new() }
    }
    fn any(&self) -> bool { self.web || self.secure || self.socks }
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}
fn home_dir() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}
// V2 独立数据目录，不与 V1 共用
fn app_data_root() -> PathBuf {
    #[cfg(target_os = "macos")]
    { home_dir().join("Library/Application Support") }
    #[cfg(target_os = "windows")]
    { std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| home_dir().join("AppData/Roaming")) }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    { std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home_dir().join(".local/share")) }
}
fn data_dir() -> PathBuf { app_data_root().join("VueClashMimoV1") }
fn state_file() -> PathBuf { data_dir().join("state.json") }
fn traffic_stats_file() -> PathBuf { data_dir().join("traffic-stats.json") }
fn traffic_log_file() -> PathBuf { data_dir().join("logs").join("traffic.log") }
fn core_log_file() -> PathBuf { data_dir().join("logs").join("core.log") }
fn error_log_file() -> PathBuf { data_dir().join("logs").join("error.log") }
fn config_file() -> PathBuf { data_dir().join("mihomo").join("config.yaml") }

const MIXED_PORT: u16 = 47617;
const CONTROL_PORT: u16 = 19092;
const DNS_PORT: u16 = 1055;
const IP_CHECK_START: u16 = 47618;
const IP_CHECK_END: u16 = 47637;
const HOT_PORT: u16 = 47638; // 界面热更新本地静态服务器（只绑 127.0.0.1）
const SINGLE_PORT: u16 = 47639; // 单实例锁+聚焦通道（只绑 127.0.0.1）；离线缓存无 tauri-plugin-single-instance，用 std 等价实现，不新增依赖
// V1 端口组（44617/19090/1053/44618-44637）与 V2 自己的控制/DNS/查IP端口都不许设成混合端口
const AVOID_PORTS: [u16; 45] = [7897,17897,44617,19090,1053,45617,19091,1054,46619,46620,19092,1055,47638,47639,3306,6379,11211,2375,5432,27017,8080,8000,5050,22,80,443,53,25,110,143,993,995,587,465,1433,1521,9200,5601,5672,15672,9092,2181,8848,3000,5000];
const RESERVED: [&str; 7] = ["PROXY", "GLOBAL", "DIRECT", "REJECT", "全球智能", "香港智能", "AI专用"];
const SUPPORTED: [&str; 10] = ["vless", "vmess", "trojan", "ss", "hysteria2", "tuic", "wireguard", "anytls", "http", "socks5"];

fn validate_port(v: &Value) -> Result<u16, String> {
    let n = v.as_f64().unwrap_or(0.0);
    if n.fract() != 0.0 || n < 1024.0 || n > 65535.0 { return Err("端口要在 1024–65535 之间".into()); }
    let n = n as u16;
    if AVOID_PORTS.contains(&n) || [5173u16, 8888, 9000].contains(&n)
        || (44618..=44637).contains(&n) || (45618..=45637).contains(&n) || (IP_CHECK_START..=IP_CHECK_END).contains(&n) {
        return Err(format!("{} 是常用端口或现有 V1/V2/本应用正在用的端口，会冲突，换一个", n));
    }
    Ok(n)
}
fn normalize_type(t: &str) -> String {
    let x = t.to_lowercase();
    if x == "shadowsocks" { "ss".into() } else { x }
}
fn count_types(proxies: &[Value]) -> Value {
    let mut m = Map::new();
    for p in proxies {
        let ty = normalize_type(p.get("type").and_then(|v| v.as_str()).unwrap_or(""));
        let ty = if ty.is_empty() { "无type".to_string() } else { ty };
        let c = m.get(&ty).and_then(|v| v.as_u64()).unwrap_or(0);
        m.insert(ty, json!(c + 1));
    }
    Value::Object(m)
}
fn yaml_to_json(v: serde_yaml::Value) -> Value {
    match v {
        serde_yaml::Value::Null => Value::Null,
        serde_yaml::Value::Bool(b) => json!(b),
        serde_yaml::Value::Number(n) => {
            if let Some(i) = n.as_i64() { json!(i) }
            else if let Some(u) = n.as_u64() { json!(u) }
            else if let Some(f) = n.as_f64() { json!(f) }
            else { Value::Null }
        }
        serde_yaml::Value::String(s) => json!(s),
        serde_yaml::Value::Sequence(a) => Value::Array(a.into_iter().map(yaml_to_json).collect()),
        serde_yaml::Value::Mapping(m) => {
            let mut o = Map::new();
            for (k, val) in m {
                let key = match k { serde_yaml::Value::String(s) => s, other => format!("{:?}", other) };
                o.insert(key, yaml_to_json(val));
            }
            Value::Object(o)
        }
        serde_yaml::Value::Tagged(t) => yaml_to_json(t.value),
    }
}
fn parse_yaml(text: &str) -> Option<Value> {
    serde_yaml::from_str::<serde_yaml::Value>(text).ok().map(yaml_to_json)
}
fn to_yaml(v: &Value) -> String {
    serde_yaml::to_string(v).unwrap_or_default()
}
fn parse_subscription(sub: &Value) -> Option<Value> {
    sub.get("raw").and_then(|r| r.as_str()).and_then(parse_yaml)
}
fn subs(state: &Value) -> Vec<Value> {
    state.get("subscriptions").and_then(|v| v.as_array()).cloned().unwrap_or_default()
}
fn current_sub(state: &Value) -> Option<Value> {
    let list = subs(state);
    let id = state.get("currentSubId").and_then(|v| v.as_str()).unwrap_or("");
    list.iter().find(|s| s.get("id").and_then(|v| v.as_str()) == Some(id)).cloned().or_else(|| list.first().cloned())
}
fn sanitize_sub(s: &Value) -> Value { sanitize_sub_with(s, 24) }
/// 脱敏 + 用量派生：remaining 旧订阅缺字段时按 total-used 补算；
/// nextAutoUpdateAt = updatedAt + 间隔（间隔 0 或无 updatedAt 时为 0，界面显示关/0）。
fn sanitize_sub_with(s: &Value, auto_hours: u64) -> Value {
    let mut o = s.as_object().cloned().unwrap_or_default();
    o.remove("raw"); o.remove("url"); o.remove("urlEnc");
    let total = o.get("total").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let used = o.get("used").and_then(|v| v.as_f64()).unwrap_or(0.0);
    if o.get("remaining").and_then(|v| v.as_f64()).is_none() {
        o.insert("remaining".into(), json!(if total > 0.0 { (total - used).max(0.0) } else { 0.0 }));
    }
    let updated_at = o.get("updatedAt").and_then(|v| v.as_i64()).unwrap_or(0);
    let next = if auto_hours > 0 && updated_at > 0 {
        updated_at + (auto_hours as i64) * 3600 * 1000
    } else { 0 };
    o.insert("nextAutoUpdateAt".into(), json!(next));
    Value::Object(o)
}
/// 订阅是否到期该自动更新（纯函数）：间隔 0 永不；无 updatedAt 视为到期（补一次）；
/// 失败重试节流 last_attempt 后 1 小时内不再试，防每分钟锤订阅站。
fn sub_auto_due(updated_at: i64, auto_hours: u64, now: i64, last_attempt: i64) -> bool {
    if auto_hours == 0 { return false; }
    if last_attempt > 0 && now - last_attempt < 3600 * 1000 { return false; }
    updated_at <= 0 || now - updated_at >= (auto_hours as i64) * 3600 * 1000
}
fn is_us_node(name: &str) -> bool {
    let bare = strip_sub_prefix(name);
    ["美国","🇺🇸","洛杉矶","纽约","硅谷","西雅图","芝加哥","达拉斯","凤凰城","圣何塞","波特兰","丹佛","亚特兰大","迈阿密","United States","USA","Los Angeles","New York","Seattle","Chicago","Dallas","San Jose","Phoenix","Portland","Denver","Atlanta","Miami","Ashburn"]
        .iter().any(|k| bare.contains(k))
        || bare.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == "US")
}
/// Mihomo 内置伪节点/策略别名：不是真实出口，不能作为自动切换候选，
/// 也不能参与测速排序。真机 2026-12-30：真实节点全 503 时 COMPATIBLE 测速 78ms，
/// 被旧过滤漏放后误当选，随后报「找不到包含候选节点的订阅分组」。
fn is_builtin_proxy_name(name: &str) -> bool {
    matches!(name, "DIRECT" | "REJECT" | "REJECT-DROP" | "PASS" | "PASS-RULE" | "COMPATIBLE" | "GLOBAL" | "PROXY")
}
/// 服务商在流量用尽/到期时下发的占位节点名（不是真实出口，也不可测速/当选）。
/// 真机 2026-12-30 20:48：Ghelper 配额用尽后订阅只返回一个 `[Ghepler] 流量已用完`（server 127.0.0.1:1），
/// 旧逻辑仍把它当节点去连，报「节点超时且无可用节点」，没有提示流量已用尽。
fn is_quota_placeholder_name(name: &str) -> bool {
    let n = name.to_lowercase();
    ["流量已用完", "流量用尽", "流量用完", "流量耗尽", "已用尽", "已用完", "流量不足",
     "订阅已到期", "套餐已到期", "已到期", "已过期", "expired", "traffic exhausted", "quota exceeded"]
        .iter().any(|m| n.contains(m))
}
fn is_hk_node(name: &str) -> bool {
    name.contains("香港") || name.contains("Hong Kong") || name.contains("🇭🇰")
        || name.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w.eq_ignore_ascii_case("HK"))
}
fn strip_sub_prefix(name: &str) -> String {
    let n = name.trim();
    if n.starts_with('[') {
        if let Some(i) = n.find(']') { return n[i + 1..].trim().to_string(); }
    }
    n.to_string()
}

