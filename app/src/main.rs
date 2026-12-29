#![windows_subsystem = "windows"]
//! Cloud Brain pour Windows : une fenêtre, une icône près de l'horloge, le moteur en arrière-plan.
use cloudbrain::engine::{self, Hooks};
use cloudbrain::util::quiet_std;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
use tauri_plugin_notification::NotificationExt;

static APP: OnceLock<AppHandle> = OnceLock::new();
static SHOWN_ONCE: AtomicBool = AtomicBool::new(false);
static HIDE_TOLD: AtomicBool = AtomicBool::new(false);

fn show(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn notify(title: String, body: String) {
    if let Some(app) = APP.get() {
        let _ = app.notification().builder().title(title).body(body).show();
    }
}

/// Ferme l'ancienne version (Python) qui occupe encore le port.
fn kill_port(port: u16) {
    let mut cmd = std::process::Command::new("netstat");
    cmd.args(["-ano", "-p", "tcp"]);
    quiet_std(&mut cmd);
    let Ok(out) = cmd.output() else { return };
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() >= 5 && cols[1].ends_with(&format!(":{port}")) && cols[3] == "LISTENING" {
            let mut k = std::process::Command::new("taskkill");
            k.args(["/PID", cols[4], "/F"]);
            quiet_std(&mut k);
            let _ = k.output();
        }
    }
}

fn main() {
    if std::env::var_os("BRAIN_HEADLESS").is_some() {
        // Moteur seul, sans fenêtre ni icône (tests) : ne réveille pas l'instance déjà ouverte.
        let rt = tokio::runtime::Runtime::new().expect("runtime");
        rt.block_on(async {
            let _engine = engine::start(Hooks::none()).await.expect("moteur");
            std::future::pending::<()>().await;
        });
        return;
    }
    // Une mise à jour faite pendant que l'app tournait a laissé l'ancien programme de côté : on le range.
    if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
        let _ = std::fs::remove_file(dir.join("CloudBrain.old.exe"));
    }
    let tray_only = std::env::args().any(|a| a == "--tray");
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show(app)))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec!["--tray"])))
        .setup(move |app| {
            let handle = app.handle().clone();
            let _ = APP.set(handle.clone());
            let hooks = Hooks {
                notify: Box::new(notify),
                autostart: Box::new(|set| {
                    let Some(app) = APP.get() else { return false };
                    let m = app.autolaunch();
                    if let Some(on) = set {
                        let _ = if on { m.enable() } else { m.disable() };
                    }
                    m.is_enabled().unwrap_or(false)
                }),
                show: Box::new(|| {
                    if let Some(app) = APP.get() {
                        let a = app.clone();
                        let _ = app.run_on_main_thread(move || show(&a));
                    }
                }),
                pick_folder: Box::new(|start| {
                    let app = APP.get()?;
                    let mut d = app.dialog().file().set_title("Dossier des sauvegardes de Cloud Brain");
                    if let Some(dir) = start.filter(|p| p.is_dir()) {
                        d = d.set_directory(dir);
                    }
                    d.blocking_pick_folder().and_then(|p| p.into_path().ok())
                }),
            };
            let started = tauri::async_runtime::block_on(engine::start(hooks));
            let e = match started {
                Ok(e) => e,
                Err(err) => {
                    let busy = err.downcast_ref::<std::io::Error>().map(|x| x.kind() == std::io::ErrorKind::AddrInUse).unwrap_or(false);
                    let port = cloudbrain::config::load().port;
                    if busy {
                        let h = handle.clone();
                        app.dialog()
                            .message("Une autre version de Cloud Brain est encore ouverte (sans doute l'ancienne, en Python). La fermer pour démarrer la nouvelle ?")
                            .title("Cloud Brain")
                            .buttons(MessageDialogButtons::OkCancelCustom("Fermer l'ancienne".into(), "Annuler".into()))
                            .show(move |yes| {
                                if yes {
                                    kill_port(port);
                                    std::thread::sleep(std::time::Duration::from_millis(800));
                                    h.restart();
                                } else {
                                    h.exit(0);
                                }
                            });
                    } else {
                        let h = handle.clone();
                        app.dialog().message(format!("Cloud Brain n'a pas pu démarrer :\n{err}")).title("Cloud Brain").show(move |_| h.exit(1));
                    }
                    return Ok(());
                }
            };
            let port = e.settings().port;
            let url = format!("http://127.0.0.1:{port}/");
            WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url.parse().expect("url")))
                .title("Cloud Brain")
                .inner_size(1280.0, 840.0)
                .min_inner_size(420.0, 560.0)
                .visible(false)
                .on_navigation(move |u| {
                    let ok = u.host_str() == Some("127.0.0.1") && u.port() == Some(port);
                    if !ok && (u.scheme() == "http" || u.scheme() == "https") {
                        let _ = std::process::Command::new("explorer").arg(u.as_str()).spawn();
                    }
                    ok
                })
                .on_page_load(move |w, payload| {
                    if payload.event() == PageLoadEvent::Finished && !tray_only && !SHOWN_ONCE.swap(true, Ordering::SeqCst) {
                        let _ = w.show();
                        let _ = w.set_focus();
                    }
                })
                .build()?;

            let open = MenuItem::with_id(app, "open", "Ouvrir Cloud Brain", true, None::<&str>)?;
            let notes = MenuItem::with_id(app, "notes", "Dossier des notes", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quitter", true, None::<&str>)?;
            let sep = PredefinedMenuItem::separator(app)?;
            let menu = Menu::with_items(app, &[&open, &notes, &sep, &quit])?;
            let vault = e.settings().vault_dir;
            TrayIconBuilder::with_id("main")
                .icon(Image::from_bytes(include_bytes!("../icons/icon.png"))?)
                .tooltip("Cloud Brain")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(move |app, event| match event.id().as_ref() {
                    "open" => show(app),
                    "notes" => {
                        let _ = std::process::Command::new("explorer").arg(&vault).spawn();
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                        show(tray.app_handle());
                    }
                })
                .build(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
                if !HIDE_TOLD.swap(true, Ordering::SeqCst) {
                    notify("Cloud Brain tourne toujours".into(), "Ton téléphone peut continuer d'envoyer des vidéos. L'icône est près de l'horloge.".into());
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("Cloud Brain");
}
