pub struct Shared {
    state: Value,
    logs: Vec<Value>,
    core: Option<Child>,
    core_pid: u32,
    core_started_at: i64,
    run: RunState, // 单一事实源：模式/代理状态机/TUN/启停互斥/代次（runstate.rs）
    quitting: bool,
    proxy_lease: Option<ProxyLease>, // 本软件系统代理租约：只修改/释放租约记录的服务与协议
    last_totals: (u64, u64, i64), // up, down, t_ms
    speed: Value,
    last_proxy_speed: Option<Value>,
    traffic: Option<Value>,
    traffic_dirty: bool,
    traffic_saved_at: i64,
    poll_fail_logged: bool,
    last_callback_alert_at: i64,
    node_switch_at: i64,
    node_switching: bool,
    log_write_count: u64,
    app: Option<AppHandle>,
    net_cache: Option<(i64, Value)>,
    traffic_prev: HashMap<String, (u64, u64, i64)>,
    proxy_cache: Option<(i64, Value)>,
    proxy_busy: bool, // 正在切换系统代理端口/开关（看门狗此间不判定“外部关闭/被接管”，防半途误判）
    recovered_from: Vec<String>,
    last_unsupported_key: String,
    tun_learn_deadline: i64,
    last_error_log_key: String,
    last_error_log_at: i64,
    pending_focus: bool, // 第二实例请求聚焦时主窗口还没建好，先记下，setup 后补聚焦
    config_fingerprint: u64, // 上次 mihomo -t 校验通过的配置指纹，没变不重跑校验
    core_log_offset: u64, // root 内核日志直写 core.log，轮询尾随读新增行查 dial 超时（u64::MAX=未初始化）
    restart_fails: u32, // 自动拉起内核连续失败次数（指数退避，成功清零）
    restart_next_at: i64, // 下次允许自动拉起的时间戳 ms（0=立即）
}
pub type SharedState = Arc<Mutex<Shared>>;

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
}
impl ProxyLease {
    fn has(&self, kind: &str) -> bool {
        match kind { "web" => self.web, "secure" => self.secure, "socks" => self.socks, _ => false }
    }
    fn from_state(service: String, host: String, port: u16, generation: u64, st: &Value) -> Self {
        let ours = |k: &str| st.get(k).map(|x| !x.is_null() && is_ours(x, port as u64)).unwrap_or(false);
        Self { service, host, port, generation, web: ours("web"), secure: ours("secure"), socks: ours("socks") }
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
fn sanitize_sub(s: &Value) -> Value {
    let mut o = s.as_object().cloned().unwrap_or_default();
    o.remove("raw"); o.remove("url");
    Value::Object(o)
}
fn is_us_node(name: &str) -> bool {
    let bare = strip_sub_prefix(name);
    ["美国","🇺🇸","洛杉矶","纽约","硅谷","西雅图","芝加哥","达拉斯","凤凰城","圣何塞","波特兰","丹佛","亚特兰大","迈阿密","United States","USA","Los Angeles","New York","Seattle","Chicago","Dallas","San Jose","Phoenix","Portland","Denver","Atlanta","Miami","Ashburn"]
        .iter().any(|k| bare.contains(k))
        || bare.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == "US")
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

