// 退出兜底：kill / 系统关机注销 / 活动监视器“退出”发来的是 SIGTERM/SIGINT/SIGHUP，不会走 Tauri 的
// RunEvent::ExitRequested，进程直接死掉会把 root 内核留成孤儿、系统代理仍指着死端口（用户反馈过断网）。
// 信号处理函数里只置原子标记（异步信号安全），由后台线程去调 cleanup（关系统代理、停内核）再退出。
static TERM_REQ: AtomicBool = AtomicBool::new(false);
extern "C" fn on_term_signal(_sig: libc::c_int) { TERM_REQ.store(true, Ordering::SeqCst); }
fn install_term_cleanup(shared: SharedState) {
    #[cfg(unix)]
    unsafe {
        let h = on_term_signal as extern "C" fn(libc::c_int) as usize;
        libc::signal(libc::SIGTERM, h);
        libc::signal(libc::SIGINT, h);
        libc::signal(libc::SIGHUP, h);
    }
    if let Err(e) = spawn_named("term-cleanup-watcher", move || loop {
        std::thread::sleep(Duration::from_millis(120));
        if TERM_REQ.load(Ordering::SeqCst) {
            push_log(&shared, "收到退出信号（SIGTERM/SIGINT），退出前清理：关系统代理、停内核");
            cleanup(&shared);
            std::process::exit(0);
        }
    }) {
        // 线程创建失败时进程仍可运行，但 SIGTERM/SIGINT 不会走 cleanup（系统代理/内核可能残留）
        append_error_log_direct(&format!("level=error 退出信号清理线程创建失败（{}）：SIGTERM/SIGINT 退出时不会自动关闭系统代理/停止内核", e));
    }
}

pub fn run() {
    // P0-008：第一件事装 panic 钩子，任何线程 panic 都写 logs/panic.log 与 error.log（不取 Shared 锁）
    install_panic_hook();
    // 单实例检查必须在读状态/起内核之前：第二实例什么都不碰，只聚焦已有窗口后退出
    let single_listener = single_instance_gate();
    let (state, recovered) = load_state_recover();
    let run0 = RunState::new(state.get("tun").and_then(|v| v.as_bool()).unwrap_or(false));
    let shared: SharedState = Arc::new(Shared::new(state, recovered, run0));
    if let Some(listener) = single_listener {
        start_single_instance_listener(listener, shared.clone());
    }
    install_term_cleanup(shared.clone());
    let shared_setup = shared.clone();
    let shared_event = shared.clone();
    let shared_run = shared.clone();
    tauri::Builder::default()
        .manage(shared)
        .invoke_handler(tauri::generate_handler![bridge])
        .setup(move |app| {
            shared_setup.lock_ui().app = Some(app.handle().clone());
            if shared_setup.lock_ui().pending_focus {
                shared_setup.lock_ui().pending_focus = false;
                focus_main_window(&shared_setup);
            }
            start_hot_update(&shared_setup, app.handle());
            { let mut sh = lock_bg(&shared_setup); load_traffic(&mut sh); finalize_traffic(&mut sh); }
            recompute_quota_state_from_state(&shared_setup);
            // P0-005：常驻循环由监督器托管：panic/意外返回 → 写 error.log → 退避重启，不再静默消失
            spawn_supervised(&shared_setup, "polling-loop", polling_loop);
            spawn_supervised(&shared_setup, "watchdog-loop", watchdog_loop);
            spawn_supervised(&shared_setup, "sub-auto-update-loop", sub_auto_update_loop);
            let (recovered, has_sub, n_sub) = { let sh = lock_bg(&shared_setup);
                (sh.recovered_from.clone(), !subs(&sh.state).is_empty(), subs(&sh.state).len()) };
            let s3 = shared_setup.clone();
            let s3_err = shared_setup.clone();
            let startup = spawn_named("startup-recover-and-core", move || {
                if !recovered.is_empty() {
                    push_log(&s3, &format!("首次启动只从 V1 复制了订阅 URL：{}，共 {} 条；V2 独立数据目录 {}，节点由 V2 自己下载，之后两版互不影响",
                        recovered.join("、"), n_sub, data_dir().display()));
                }
                // P0-004：上次运行未完成（进程崩溃/强杀留下 in_progress/aborted/rollback_incomplete）的外部副作用事务先做核对性恢复
                let r = recover_pending_transactions(&s3);
                let n_recovered = r.get("recovered").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
                let n_failed = r.get("failed").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
                if n_recovered > 0 || n_failed > 0 {
                    push_log(&s3, &format!("启动恢复未完成事务：已恢复 {} 条、失败 {} 条、仍待处理 {}", n_recovered, n_failed,
                        r.get("pending").and_then(|v| v.as_u64()).unwrap_or(0)));
                    if n_failed > 0 {
                        push_log(&s3, "level=error 部分未完成事务恢复失败，已保留记录可在设置页重试；详见 error.log");
                    }
                }
                {
                    let mut downloaded = false;
                    if !recovered.is_empty() {
                    // 只复制了 URL：V2 自己下载节点写入自己的 state，不用 V1 的 raw
                    let urls: Vec<(String,String)> = { let sh = lock_bg(&s3); subs(&sh.state).iter().filter_map(|s| Some((s.get("id")?.as_str()?.to_string(), s.get("url")?.as_str()?.to_string()))).collect() };
                    for (id, url) in urls {
                        match download_sub(&url) {
                            Ok(data) => {
                                downloaded = true;
                                let sh = {
                                    let mut sh = lock_bg(&s3);
                                    if let Some(list) = sh.state.get_mut("subscriptions").and_then(|v| v.as_array_mut()) {
                                        for s in list.iter_mut() {
                                            if s.get("id").and_then(|v| v.as_str()) == Some(id.as_str()) {
                                                if let (Some(o), Some(d)) = (s.as_object_mut(), data.as_object()) {
                                                    for (k, v) in d { o.insert(k.clone(), v.clone()); }
                                                }
                                            }
                                        }
                                    }
                                    sh
                                };
                                // P0-001：先放 Shared 锁再落盘
                                persist_after_unlock(&s3, sh, "background-or-best-effort state update");
                                recompute_quota_state_from_state(&s3);
                                push_log(&s3, "V2 已用复制的订阅 URL 自己下载节点");
                            }
                            Err(e) => push_log(&s3, &format!("level=error V2 用复制的 URL 下载订阅失败（URL 已保留，点更新重试）：{}", e)),
                        }
                    }
                    // 修复 V1 种子启动竞态：轮询线程可能已先以空直连配置拉起内核，download_sub 只写 state，
                    // 不热重载的话节点页会一直空到手动操作；下载成功且内核已在跑时立即 reload 应用新配置
                    if downloaded && core_running(&s3) {
                        match reload_core(&s3) { Ok(_) => push_log(&s3, "V2 种子订阅下载完成，已热重载内核生效"), Err(e) => push_log(&s3, &format!("level=error V2 种子订阅热重载失败：{}", e)) }
                    }
                }
                // 启动恢复：当前主用服务仍指向本软件 → 重建租约并置 Active（强杀残留也能安全关闭）；
                // 否则若其他代理软件占着 → Yielded 等用户手动开启；都不满足 → Off。
                let lease = lease_from_current_active(&s3);
                let ours = lease.is_some();
                if let Some(lease) = lease {
                    let svc = lease.service.clone();
                    let mut sh = lock_bg(&s3);
                    sh.runtime.proxy_lease = Some(lease);
                    sh.runtime.run.mark_proxy_active(Some(svc));
                    sh.ui.proxy_cache = None;
                } else if let Some(other) = foreign_occupancy(&s3) {
                    let mut sh = lock_bg(&s3);
                    sh.runtime.run.mark_proxy_yielded(other);
                    sh.ui.proxy_cache = None;
                }
                // 启动核对终端注入：系统代理仍由本软件接管（残留租约重建）就按当前端口刷新注入、清旧端口残留；
                // 未接管（含 TUN 单独开启、其他软件占用）就清掉上次崩溃/强杀残留的注入并还原接管前行。
                let env_note = if ours { set_terminal_env(&s3, true) } else { set_terminal_env(&s3, false) };
                push_log(&s3, &format!("启动终端注入核对（系统代理{}）：{}", if ours { "本软件接管中" } else { "未接管" }, env_note));
                let tun_on = lock_bg(&s3).state.get("tun").and_then(|v| v.as_bool()).unwrap_or(false);
                // 内核常驻（抄 Clash Verge）：有订阅就起内核，系统代理/TUN 开关只改指向/配置
                match ensure_core(&s3) {
                        Ok(m) => push_log(&s3, &format!("{}（内核常驻，系统代理{}、TUN{}）", m,
                            if ours { "已开" } else { "未开" }, if tun_on { "已开" } else { "未开" })),
                        Err(e) => push_log(&s3, &format!("level=error 内核自动启动失败：{}", e)),
                    }
                    if !has_sub { push_log(&s3, "level=warning 打开软件未找到订阅：内核以直连空配置常驻，先到「订阅」页导入，导入后热重载生效"); }
                }
            });
            if let Err(e) = startup {
                // 启动任务线程创建失败不阻塞界面；但必须留下明确日志，用户至少知道自动起内核/恢复订阅没执行
                push_log(&s3_err, &format!("level=error 启动恢复/内核拉起线程创建失败（{}）：订阅恢复与内核自动启动未执行，可手动操作重试", e));
            }
            Ok(())
        })
        .on_window_event(move |window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                // 点 X（红点）与退出是两件事，必须区分（学 Clash Verge）：
                // - 点 X = CloseRequested：prevent_close + hide，隐藏到后台，
                //   内核常驻、系统代理/TUN 不动，点 Dock 图标 Reopen 恢复窗口。
                // - Dock「退出」/Cmd+Q = NSApp terminate，不靠关窗：tao 未实现
                //   applicationShouldTerminate，终止直达 applicationWillTerminate，
                //   Tauri 以 RunEvent::Exit（及 ExitRequested）送达，在下面 cleanup
                //   还原网络、停内核后结束进程。prevent_close 只拦这一次关窗，
                //   拦不住 NSApp 终止流程，所以 Dock 退出仍一次完全退出。
                // 已在退出清理中（quitting）时不再拦截关窗，放行窗口销毁。
                let quitting = shared_event.lock_runtime().quitting;
                if quitting {
                    append_core_log_direct("退出清理中收到窗口关闭，放行关窗");
                    return;
                }
                api.prevent_close();
                let _ = window.hide();
                append_core_log_direct("点 X 隐藏到后台（不退出，内核常驻）");
            }
        })
        .build(tauri::generate_context!())
        .expect("VueClashMimo V1 启动失败")
        .run(move |app_handle, event| {
            match event {
                tauri::RunEvent::ExitRequested { .. } => {
                    // Cmd+Q / Dock「退出」一次完全退出：先直写日志证明事件已触发，再 cleanup
                    // 还原网络、清终端注入、停内核，随后直接结束进程，不等窗口关闭。
                    append_core_log_direct("收到 ExitRequested（Cmd+Q/Dock 退出）");
                    cleanup(&shared_run);
                    std::process::exit(0);
                }
                tauri::RunEvent::Exit => {
                    // macOS Dock「退出」/Cmd+Q 的主路径：NSApp terminate 直达
                    // applicationWillTerminate，Tauri 送 RunEvent::Exit（不一定有
                    // ExitRequested）。在此同步 cleanup 还原网络、清终端注入、
                    // 停内核（内部有界等待、幂等），随后直接结束进程，
                    // 一次完全退出、不留后台残留。
                    append_core_log_direct("收到 RunEvent::Exit（Dock 退出/Cmd+Q），退出清理");
                    cleanup(&shared_run);
                    std::process::exit(0);
                }
                #[cfg(target_os = "macos")]
                tauri::RunEvent::Reopen { .. } => {
                    if let Some(w) = app_handle.get_webview_window("main") {
                        let _ = w.show();
                        let _ = w.set_focus();
                    }
                }
                _ => {}
            }
        });
}
fn append_core_log_direct(line: &str) {
    // 退出清理入口直写文件、不取锁：cleanup 若卡在取锁，日志里仍能看到它已开始。
    let f = core_log_file();
    if let Some(d) = f.parent() { let _ = std::fs::create_dir_all(d); }
    if let Ok(mut fh) = std::fs::OpenOptions::new().create(true).append(true).open(&f) {
        let _ = writeln!(fh, "{} {}", chrono::Utc::now().to_rfc3339(), line);
    }
}
fn cleanup(shared: &SharedState) {
    // 入口先直写日志再取锁：Dock 退出若卡在取锁，日志也能证明 cleanup 已被触发。
    append_core_log_direct("退出清理入口");
    if shared.lock_runtime().quitting {
        append_core_log_direct("退出清理已执行过，跳过重复清理");
        return;
    }
    append_core_log_direct("退出清理开始：还原网络、清终端注入、停内核");
    // 退出还原接管前网络配置：终端注入先同步清（快，不等 networksetup/停内核，超时也不残留 47617）、
    // TUN 意愿置关并落盘（停内核撤 utun/路由，下次启动不自动恢复 TUN）、
    // 系统代理在并行线程里按租约还原接管前原值（接管前死端口只关闭不还原）。
    let tun_was_on = {
        let mut sh = lock_bg(&shared);
        if sh.runtime.quitting { return; }
        sh.runtime.quitting = true;
        finalize_traffic(&mut sh);
        save_traffic(&mut sh, true);
        let t = sh.state.get("tun").and_then(|v| v.as_bool()).unwrap_or(false);
        if t {
            if let Some(o) = sh.state.as_object_mut() { o.insert("tun".into(), json!(false)); }
            sh.runtime.run.tun = false;
        }
        t
    };
    if tun_was_on {
        let sh = lock_bg(shared);
        persist_after_unlock(shared, sh, "exit restore tun off");
        push_log(shared, "退出还原：TUN 已置关并落盘（停内核撤虚拟网卡/分流路由）");
    }
    let env_note = set_terminal_env(shared, false);
    if env_note.contains("失败") {
        push_log(shared, &format!("level=error 退出还原终端注入失败：{}", env_note));
    } else {
        push_log(shared, &format!("退出还原终端注入：{}", env_note));
    }
    // 清理最多等 8 秒：关系统代理并还原接管前原值（只处理仍指向本软件的项）与停内核**并行**。
    // 旧写法串行先 networksetup 后 stop_core，多网卡服务时 networksetup 可能吃满 8 秒，stop_core 还没发出
    // 进程就退出，留下孤儿 root 内核占 47617/19092。两件事互不依赖，并行后最慢一项完成即可。
    let shared2 = shared.clone();
    let shared3 = shared.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    let tx2 = tx.clone();
    let tx_fail = tx.clone();
    let tx2_fail = tx2.clone();
    // P0-005：清理线程创建失败不能干等 8 秒超时：立刻向等待端回报，让退出继续
    if spawn_named("cleanup-proxy", move || { stop_system_proxy_only(&shared2); let _ = tx.send(()); }).is_err() {
        let _ = tx_fail.send(());
        push_log(shared, "level=error 退出清理：关系统代理线程创建失败，本次退出未关闭系统代理（请手动关闭或重启后处理）");
    }
    if spawn_named("cleanup-core", move || { stop_core(&shared3); let _ = tx2.send(()); }).is_err() {
        let _ = tx2_fail.send(());
        push_log(shared, "level=error 退出清理：停内核线程创建失败，本次退出可能残留内核进程（重启后由单实例/端口检查处理）");
    }
    let deadline = Instant::now() + Duration::from_secs(8);
    for _ in 0..2 {
        if rx.recv_timeout(deadline.saturating_duration_since(Instant::now())).is_err() { break; }
    }
    append_core_log_direct("退出清理结束");
}

