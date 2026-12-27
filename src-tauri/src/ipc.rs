// IPC 类型化层（抄 Clash Verge specta 纪律的轻量版）：
// 56 个字符串通道保留（界面不用大改），但参数解析与错误码集中在此，
// 不再各通道手写 as_bool/as_str 猜类型；错误带稳定错误码，前端/日志可据此分类。
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    Conflict,        // 系统代理被别的软件占用，需用户确认接管
    NoSubscription,  // 没订阅不能开代理/TUN
    PortConflict,    // 内核端口被占
    CoreNotReady,    // 内核没起来/接口无响应
    PrivilegeRequired, // 特权助手不可用
    Forbidden,       // 热更新/未知来源界面调用敏感通道被分级授权拒绝
    InvalidArg,      // 参数不对
    Unknown,
}

impl ErrorCode {
    pub fn as_str(&self) -> &'static str {
        match self {
            ErrorCode::Conflict => "CONFLICT",
            ErrorCode::NoSubscription => "NO_SUBSCRIPTION",
            ErrorCode::PortConflict => "PORT_CONFLICT",
            ErrorCode::CoreNotReady => "CORE_NOT_READY",
            ErrorCode::PrivilegeRequired => "PRIVILEGE_REQUIRED",
            ErrorCode::Forbidden => "FORBIDDEN",
            ErrorCode::InvalidArg => "INVALID_ARG",
            ErrorCode::Unknown => "UNKNOWN",
        }
    }
}

/// 从错误文案分类稳定错误码（文案仍给人看，码给程序/日志分类）。
pub fn classify_error(msg: &str) -> ErrorCode {
    if msg.starts_with("FORBIDDEN:") {
        ErrorCode::Forbidden
    } else if msg.starts_with("CONFLICT:") || msg.contains("另一个写操作正在进行中") {
        ErrorCode::Conflict
    } else if msg.contains("还没有导入订阅") || msg.contains("没有订阅") {
        ErrorCode::NoSubscription
    } else if msg.contains("端口冲突") {
        ErrorCode::PortConflict
    } else if msg.contains("特权助手") {
        ErrorCode::PrivilegeRequired
    } else if msg.contains("内核") && (msg.contains("未启动") || msg.contains("没起来") || msg.contains("无响应") || msg.contains("超时")) {
        ErrorCode::CoreNotReady
    } else if msg.contains("不对") || msg.contains("要在") || msg.contains("不能为空") {
        ErrorCode::InvalidArg
    } else {
        ErrorCode::Unknown
    }
}

/// 类型化参数：开关类通道（toggle/tun）只认 bool 或 {on:bool}，不猜字符串。
pub fn bool_arg(arg: &Value) -> Option<bool> {
    arg.as_bool().or_else(|| arg.get("on").and_then(|v| v.as_bool()))
}
/// 字符串类通道：只认字符串或 {value/name/id: 字符串}。
pub fn string_arg(arg: &Value) -> String {
    if let Some(s) = arg.as_str() {
        return s.to_string();
    }
    for k in ["value", "name", "id", "url", "text"] {
        if let Some(s) = arg.get(k).and_then(|v| v.as_str()) {
            return s.to_string();
        }
    }
    String::new()
}
/// 已知通道表：未知通道直接报 INVALID_ARG，不静默落空。
pub const CHANNELS: &[&str] = &[
    "add-rule",
    "clear-logs",
    "close-connection",
    "connections",
    "client-error",
    "copy-text",
    "delay",
    "delete-rule",
    "delete-sub",
    "geo-update",
    "get-global-extend",
    "get-kernel-config",
    "get-sub-profile",
    "get-sub-url",
    "hide-window",
    "import-sub",
    "logs",
    "mode",
    "network-info",
    "node-detail",
    "open-log-dir",
    "proxies",
    "proxy-info",
    "proxy-leftovers",
    "cleanup-proxy-leftovers",
    "read-clipboard",
    "read-traffic-log",
    "refresh-sub",
    "rename-sub",
    "reorder-subs",
    "restore-rules",
    "rules-info",
    "save-global-extend",
    "save-kernel-config",
    "save-sub-profile",
    "save-traffic-log",
    "select-node",
    "select-proxy",
    "settings",
    "speedtest",
    "state",
    "switch-sub",
    "toggle",
    "toggle-force",
    "traffic-log-size",
    "tun",
    "tx-retry",
    "tx-status",
    "link-diag",
    "node-health",
    "helper-integrity",
    "global-script-status",
    "diagnostics",
    "export-diagnostics",
    "version",
    "wifi-info",
];
pub fn known_channel(channel: &str) -> bool {
    CHANNELS.contains(&channel)
}

/// 安全项 5（2026-12-27）：热更新分级授权。
/// 界面有两种来源：打包界面（Tauri 内嵌资源，tauri://localhost 等本地 origin）
/// 与热更新界面（数据目录 renderer-dist 经 http://127.0.0.1:47638 加载，已签名验签但仍按远程来源分级）。
/// 两者共用同一个 bridge 命令，capabilities 的 remote 放行只能决定「能不能调 bridge」，
/// 分不出通道，所以在 bridge 入口按调用方窗口当前 URL 的 origin 分级：
/// - Bundled（打包界面）：全部通道。
/// - RemoteHot（热更新）/ Unknown（认不出的 origin、URL 读不到）：只许下面白名单，
///   其余一律拒绝（fail-closed，新通道默认不进白名单 = 热更新界面默认无权）。
/// 敏感通道只许打包界面：剪贴板（copy-text/read-clipboard）、订阅原文与 URL
/// （get-sub-url/get-sub-profile 及订阅增删改）、TUN（tun）、设置写入（settings）、
/// 内核/系统代理控制（toggle/toggle-force/mode/select-*/geo-update/save-kernel-config 等）、
/// 规则/扩展配置写入、主动探测（delay/speedtest/link-diag/node-health，会起内核或发流量）、
/// 文件动作（open-log-dir/export-diagnostics/clear-logs/save-traffic-log/tx-retry）。
/// 白名单只留渲染页面必需的只读/低风险状态查询；state 已脱敏订阅 raw/URL，
/// diagnostics 已脱敏。代价：热更新界面变成只读查看，改设置/切节点/开关代理须用打包界面
/// （删掉数据目录 renderer-dist 后重启即回打包界面），这是热更新远程来源分级的既定取舍。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallerTier {
    Bundled,
    RemoteHot,
    Unknown,
}

/// 按窗口 URL 的 scheme/host/port 判来源。port 传 None 表示 URL 无显式端口。
/// debug 构建的 devUrl（localhost:5174）是本机开发界面，按打包界面算；
/// release 构建里 5174 不是合法来源，落 Unknown 受限。
pub fn caller_tier(scheme: &str, host: Option<&str>, port: Option<u16>) -> CallerTier {
    let host = host.unwrap_or("");
    // 打包界面：macOS/Linux 为 tauri://localhost，Windows/Android 为 https://tauri.localhost
    if scheme == "tauri" || host == "tauri.localhost" {
        return CallerTier::Bundled;
    }
    if cfg!(debug_assertions) && scheme == "http" && host == "localhost" && port == Some(5174) {
        return CallerTier::Bundled;
    }
    // 热更新界面：本地静态服务器 127.0.0.1:47638（capabilities remote 只放行此 origin）
    if scheme == "http" && (host == "127.0.0.1" || host == "localhost") && port == Some(47638) {
        return CallerTier::RemoteHot;
    }
    CallerTier::Unknown
}

/// 热更新（及未知来源）界面可调用的只读/低风险通道白名单（8 个，审计收窄）。
/// 只留渲染必需的低敏状态：state 已脱敏（订阅 raw/URL、globalMerge/globalScript/
/// kernelConfigOverride 原文都不下发）。原始日志（logs/read-traffic-log）、诊断包
/// （diagnostics/helper-integrity）、连接目的地（connections）、规则原文（rules-info）、
/// 出口 IP 与本机网络（proxy-info/network-info/wifi-info/proxy-leftovers）一律只许打包界面。
/// 新增通道时必须在此显式评估：不加 = 热更新界面无权，这是默认安全姿态。
pub const REMOTE_ALLOWED_CHANNELS: &[&str] = &[
    "client-error",
    "global-script-status",
    "hide-window",
    "proxies",
    "state",
    "traffic-log-size",
    "tx-status",
    "version",
];

pub fn remote_allowed(channel: &str) -> bool {
    REMOTE_ALLOWED_CHANNELS.contains(&channel)
}

/// bridge 入口授权：打包界面全放行；热更新/未知来源只放行白名单，其余拒绝并说明去向。
pub fn authorize_channel(tier: CallerTier, channel: &str) -> Result<(), String> {
    match tier {
        CallerTier::Bundled => Ok(()),
        CallerTier::RemoteHot | CallerTier::Unknown if remote_allowed(channel) => Ok(()),
        CallerTier::RemoteHot | CallerTier::Unknown => Err(format!(
            "FORBIDDEN: 热更新界面（127.0.0.1:47638）无权调用敏感通道 {}；\
             该操作只允许打包界面执行（删除数据目录 renderer-dist 后重启即回打包界面）",
            channel
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn typed_args_and_codes() {
        assert_eq!(bool_arg(&json!(true)), Some(true));
        assert_eq!(bool_arg(&json!({"on": false})), Some(false));
        assert_eq!(bool_arg(&json!("yes")), None);
        assert_eq!(string_arg(&json!("美国01")), "美国01");
        assert_eq!(string_arg(&json!({"name": "x"})), "x");
        assert_eq!(classify_error("CONFLICT:系统代理现在指向 127.0.0.1:7897"), ErrorCode::Conflict);
        assert_eq!(classify_error("另一个写操作正在进行中（系统代理/TUN/设置/订阅管理等），请等它完成后再试（本次操作未执行、未提交）"), ErrorCode::Conflict);
        assert_eq!(classify_error("端口冲突：47617 已被占用"), ErrorCode::PortConflict);
        assert_eq!(classify_error("还没有导入订阅链接"), ErrorCode::NoSubscription);
        assert_eq!(classify_error("TUN 特权助手不可用"), ErrorCode::PrivilegeRequired);
        assert!(known_channel("tun"));
        assert!(known_channel("proxy-leftovers"));
        assert!(known_channel("cleanup-proxy-leftovers"));
        assert!(!known_channel("nope"));
    }

    #[test]
    fn caller_tier_by_origin() {
        // 打包界面（macOS tauri://localhost / Windows https://tauri.localhost）
        assert_eq!(caller_tier("tauri", Some("localhost"), None), CallerTier::Bundled);
        assert_eq!(caller_tier("https", Some("tauri.localhost"), None), CallerTier::Bundled);
        // 热更新界面（本地静态服务器）
        assert_eq!(caller_tier("http", Some("127.0.0.1"), Some(47638)), CallerTier::RemoteHot);
        assert_eq!(caller_tier("http", Some("localhost"), Some(47638)), CallerTier::RemoteHot);
        // 其余一律未知（受限）：外部站点、换端口冒充、无 host
        assert_eq!(caller_tier("https", Some("example.com"), None), CallerTier::Unknown);
        assert_eq!(caller_tier("http", Some("127.0.0.1"), Some(8080)), CallerTier::Unknown);
        assert_eq!(caller_tier("http", None, None), CallerTier::Unknown);
        assert_eq!(caller_tier("", None, None), CallerTier::Unknown);
    }

    #[test]
    fn remote_tier_whitelist_only_sensitive_denied() {
        // 白名单与通道表必须对得上：白名单里不许有不存在的通道、不许重复
        assert_eq!(REMOTE_ALLOWED_CHANNELS.len(), 8);
        for ch in REMOTE_ALLOWED_CHANNELS {
            assert!(known_channel(ch), "白名单通道 {} 不在 CHANNELS 里", ch);
            assert_eq!(REMOTE_ALLOWED_CHANNELS.iter().filter(|c| *c == ch).count(), 1, "白名单重复 {}", ch);
            assert!(authorize_channel(CallerTier::RemoteHot, ch).is_ok(), "热更新应可调 {}", ch);
            assert!(authorize_channel(CallerTier::Unknown, ch).is_ok(), "未知来源只读应可调 {}", ch);
        }
        // 敏感通道：热更新与未知来源都拒绝，打包界面放行
        for ch in [
            "copy-text", "read-clipboard",           // 剪贴板
            "get-sub-url", "get-sub-profile",        // 订阅 URL / 原文
            "import-sub", "refresh-sub", "delete-sub", "switch-sub",
            "rename-sub", "reorder-subs", "save-sub-profile",
            "tun", "toggle", "toggle-force", "mode", // TUN / 系统代理 / 内核控制
            "select-node", "select-proxy", "geo-update",
            "settings", "save-kernel-config", "get-kernel-config",
            "get-global-extend", "save-global-extend",
            "add-rule", "delete-rule", "restore-rules",
            "delay", "speedtest", "link-diag", "node-health", "node-detail",
            "clear-logs", "save-traffic-log", "open-log-dir",
            "cleanup-proxy-leftovers", "tx-retry", "export-diagnostics", "close-connection",
            "connections", "diagnostics", "helper-integrity", "logs", "read-traffic-log",
            "rules-info", "proxy-info", "network-info", "wifi-info", "proxy-leftovers",
        ] {
            assert!(known_channel(ch), "敏感清单里的 {} 不在 CHANNELS 里", ch);
            assert!(!remote_allowed(ch), "敏感通道 {} 不许进白名单", ch);
            let err = authorize_channel(CallerTier::RemoteHot, ch).unwrap_err();
            assert!(err.starts_with("FORBIDDEN:") && err.contains(ch), "{}", err);
            assert!(authorize_channel(CallerTier::Unknown, ch).is_err(), "未知来源应拒 {}", ch);
            assert!(authorize_channel(CallerTier::Bundled, ch).is_ok(), "打包界面应可调 {}", ch);
        }
        // 分区完整：每个已知通道要么在白名单、要么在敏感清单，不许漏分类
        assert_eq!(CHANNELS.len(), 56);
        assert_eq!(classify_error("FORBIDDEN: 热更新界面无权"), ErrorCode::Forbidden);
        assert_eq!(ErrorCode::Forbidden.as_str(), "FORBIDDEN");
    }
}
