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
    let shared: SharedState = Arc::new(Mutex::new(Shared {
        run: RunState::new(state.get("tun").and_then(|v| v.as_bool()).unwrap_or(false)),
        state, logs: Vec::new(), core: None, core_pid: 0, core_started_at: 0,
        quitting: false, proxy_lease: None,
        last_totals: (0, 0, 0), speed: json!({}),
        last_proxy_speed: None, traffic: None, traffic_dirty: false, traffic_saved_at: 0,
        poll_fail_logged: false, last_callback_alert_at: 0, node_switch_at: 0,
        node_switching: false, log_write_count: 0, app: None, net_cache: None,
        traffic_prev: HashMap::new(), proxy_cache: None, proxy_busy: false, recovered_from: recovered,
        last_unsupported_key: String::new(), tun_learn_deadline: 0,
        last_error_log_key: String::new(), last_error_log_at: 0, pending_focus: false, config_fingerprint: 0, core_log_offset: u64::MAX,
        restart_fails: 0, restart_next_at: 0,
    }));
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
            lock_bg(&shared_setup).app = Some(app.handle().clone());
            if lock_bg(&shared_setup).pending_focus {
                lock_bg(&shared_setup).pending_focus = false;
                focus_main_window(&shared_setup);
            }
            start_hot_update(&shared_setup, app.handle());
            { let mut sh = lock_bg(&shared_setup); load_traffic(&mut sh); finalize_traffic(&mut sh); }
            // P0-005：常驻循环由监督器托管：panic/意外返回 → 写 error.log → 退避重启，不再静默消失
            spawn_supervised(&shared_setup, "polling-loop", polling_loop);
            spawn_supervised(&shared_setup, "watchdog-loop", watchdog_loop);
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
                    sh.proxy_lease = Some(lease);
                    sh.run.mark_proxy_active(Some(svc));
                    sh.proxy_cache = None;
                } else if let Some(other) = foreign_occupancy(&s3) {
                    let mut sh = lock_bg(&s3);
                    sh.run.mark_proxy_yielded(other);
                    sh.proxy_cache = None;
                }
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
                let quitting = lock_bg(&shared_event).quitting;
                if cfg!(target_os = "macos") && !quitting {
                    // 点 X：不销毁，通知界面播收起动画后 hide，内核常驻；Dock 点击恢复
                    api.prevent_close();
                    let _ = window.emit("close-requested", json!({}));
                    // 主进程兜底：前端 JS 卡死/崩溃时收回调仍 500ms 后直接隐藏（否则点 X 永远关不掉）
                    let w = window.clone();
                    let w_fallback = window.clone();
                    let sh_fb = shared_event.clone();
                    let sh_fb_err = shared_event.clone();
                    if let Err(e) = spawn_named("hide-fallback", move || {
                        std::thread::sleep(Duration::from_millis(500));
                        if !lock_bg(&sh_fb).quitting && w.is_visible().unwrap_or(false) {
                            let _ = w.hide();
                        }
                    }) {
                        // 兜底线程都起不来：立刻按降级路径直接隐藏，不让点 X 关不掉
                        let _ = w_fallback.hide();
                        push_log(&sh_fb_err, &format!("level=warning 关闭兜底线程创建失败（{}），已立即隐藏窗口", e));
                    }
                } else {
                    cleanup(&shared_event);
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("VueClashMimo V1 启动失败")
        .run(move |app_handle, event| {
            match event {
                tauri::RunEvent::ExitRequested { .. } => {
                    cleanup(&shared_run);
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
fn cleanup(shared: &SharedState) {
    {
        let mut sh = lock_bg(&shared);
        if sh.quitting { return; }
        sh.quitting = true;
        finalize_traffic(&mut sh);
        save_traffic(&mut sh, true);
    }
    // 清理最多等 8 秒：关系统代理（只关指向本软件的，不还原失效快照）与停内核**并行**。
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
}

