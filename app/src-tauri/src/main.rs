// Armature Studio desktop shell.
//
// Starts the local service (service/armature_service, bundled as a signed folder build) on a free port with a
// secret token, shows its page in the main window, opens each microDuck's own Studio in its own window, and
// runs STOP ALL: the E-STOP in every duck window plus torque off on every arm (through the service).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::sync::Mutex;
use std::time::Duration;

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder};

const DUCK_PORT: u16 = 8000;

struct Service {
    child: Mutex<Option<Child>>,
    port: u16,
    token: String,
}

fn random_token() -> String {
    let mut b = [0u8; 24];
    getrandom::getrandom(&mut b).expect("no randomness available");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map(|a| a.port()).unwrap_or(8770)
}

fn valid_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && !host.starts_with(['-', '.'])
        && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

/// The bundled service (resources/armature-service/armature-service), or Python on the source tree in development.
fn service_command(app: &AppHandle, port: u16, token: &str) -> Result<Command, String> {
    let res = app.path().resource_dir().map_err(|e| e.to_string())?;
    let exe = res.join("armature-service").join(if cfg!(windows) { "armature-service.exe" } else { "armature-service" });
    let ui = res.join("ui");
    let mut cmd = if exe.is_file() {
        let mut c = Command::new(exe);
        c.arg("--ui").arg(ui);
        c
    } else {
        let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("service");
        let py = if cfg!(windows) { "python" } else { "python3" };
        let mut c = Command::new(py);
        c.current_dir(src).args(["-m", "armature_service"]);
        c
    };
    cmd.args(["--port", &port.to_string()]);
    cmd.env("ARMATURE_STUDIO_TOKEN", token); // In the environment, not the arguments, so other processes can't read it from ps
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    Ok(cmd)
}

/// POST a JSON body to the local service with the app's token. Plain HTTP/1.0 over loopback, no extra crates.
fn post_service(port: u16, token: &str, path: &str, body: &serde_json::Value) -> Result<serde_json::Value, String> {
    let mut s = TcpStream::connect_timeout(&format!("127.0.0.1:{port}").parse().unwrap(), Duration::from_secs(2))
        .map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(Duration::from_secs(6))).ok();
    let data = body.to_string();
    let req = format!(
        "POST {path} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nX-Armature-Token: {token}\r\nContent-Length: {}\r\n\r\n{data}",
        data.len()
    );
    s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut buf = String::new();
    s.take(1 << 20).read_to_string(&mut buf).map_err(|e| e.to_string())?;
    let json = buf.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("");
    serde_json::from_str(json).map_err(|e| format!("bad reply from the service: {e}"))
}

/// Press the duck's own E-STOP (its top-bar button, by its stable data-armature-id) in every open duck window.
fn stop_duck_windows(app: &AppHandle) -> Vec<serde_json::Value> {
    const PRESS: &str = "(function(){var b=document.querySelector('[data-armature-id=\"topbar.estop\"]');\
        if(b&&!b.disabled){b.click();}})();";
    app.webview_windows()
        .into_iter()
        .filter(|(label, _)| label.starts_with("duck-"))
        .map(|(label, win)| {
            let ok = win.eval(PRESS).is_ok();
            let name = win.title().unwrap_or_else(|_| "microDuck".into());
            serde_json::json!({ "id": label, "name": name, "ok": ok,
                "result": if ok { "E-STOP pressed in its window" } else { "window did not respond" } })
        })
        .collect()
}

#[tauri::command]
fn stop_all(app: AppHandle, source: Option<String>) -> Result<serde_json::Value, String> {
    let ducks = stop_duck_windows(&app);
    let svc = app.state::<Service>();
    let body = serde_json::json!({ "source": source.unwrap_or_else(|| "button".into()), "duck": ducks });
    post_service(svc.port, &svc.token, "/api/estop", &body)
}

#[tauri::command]
fn open_duck(app: AppHandle, id: String, host: String, name: Option<String>) -> Result<(), String> {
    let host = host.trim().to_lowercase();
    if !valid_host(&host) || id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("Invalid duck".into());
    }
    let label = format!("duck-{id}");
    if let Some(win) = app.get_webview_window(&label) {
        let _ = win.unminimize();
        let _ = win.set_focus();
        return Ok(());
    }
    let url: tauri::Url = format!("http://{host}:{DUCK_PORT}/").parse().map_err(|e| format!("{e}"))?;
    let title = format!("{} · {host}", name.unwrap_or_else(|| "microDuck".into()));
    // Runs on every page the duck serves in this window: Esc is STOP ALL here too (not while a dialog is open).
    let init = "window.__ARMATURE_DESKTOP__ = true;\
        window.addEventListener('keydown', function (e) {\
          if (e.key !== 'Escape' || e.repeat || document.querySelector('dialog[open]')) return;\
          var t = window.__TAURI__ && window.__TAURI__.core; if (t) t.invoke('stop_all', { source: 'Esc (duck window)' });\
        }, true);";
    WebviewWindowBuilder::new(&app, &label, WebviewUrl::External(url))
        .title(title)
        .inner_size(1400.0, 900.0)
        .min_inner_size(960.0, 640.0)
        .initialization_script(init)
        .build()
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn start_service(app: &AppHandle) -> Result<(), String> {
    let svc = app.state::<Service>();
    let mut child = service_command(app, svc.port, &svc.token)?.spawn().map_err(|e| format!("could not start: {e}"))?;
    let out = child.stdout.take().ok_or("no service output")?;
    let err = child.stderr.take();
    *svc.child.lock().unwrap() = Some(child);
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            if line.starts_with("ARMATURE_STUDIO_READY ") {
                let _ = tx.send(line["ARMATURE_STUDIO_READY ".len()..].trim().to_string());
            }
        }
    });
    let errlog = std::sync::Arc::new(Mutex::new(String::new()));
    if let Some(err) = err {
        let errlog = errlog.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                let mut s = errlog.lock().unwrap();
                if s.len() < 8000 {
                    s.push_str(&line);
                    s.push('\n');
                }
            }
        });
    }
    let handle = app.clone();
    std::thread::spawn(move || {
        let win = handle.get_webview_window("main");
        match rx.recv_timeout(Duration::from_secs(30)) {
            Ok(url) => {
                if let (Some(win), Ok(u)) = (win, url.parse::<tauri::Url>()) {
                    let _ = win.navigate(u);
                }
            }
            Err(_) => {
                let msg = errlog.lock().unwrap().clone();
                if let Some(win) = win {
                    let text = serde_json::to_string(&format!("The service did not start within 30 s.\n{msg}")).unwrap();
                    let _ = win.eval(&format!("window.bootError && window.bootError({text})"));
                }
            }
        }
    });
    Ok(())
}

fn stop_service(app: &AppHandle) {
    if let Some(svc) = app.try_state::<Service>() {
        if let Some(mut child) = svc.child.lock().unwrap().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn main() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.unminimize();
                let _ = win.set_focus();
            }
        }))
        .manage(Service { child: Mutex::new(None), port: free_port(), token: random_token() })
        .invoke_handler(tauri::generate_handler![stop_all, open_duck])
        .on_window_event(|win, event| {
            // Closing the main window quits Studio: duck windows close and the service stops.
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                if win.label() == "main" {
                    win.app_handle().exit(0);
                }
            }
        })
        .setup(|app| {
            let stop = MenuItem::with_id(app, "stop-all", "STOP ALL", true, Some("CmdOrCtrl+."))?;
            let home = MenuItem::with_id(app, "home", "Home", true, Some("CmdOrCtrl+Shift+H"))?;
            let reload = MenuItem::with_id(app, "reload", "Reload", true, Some("CmdOrCtrl+R"))?;
            let app_menu = Submenu::with_items(app, "Armature Studio", true, &[
                &PredefinedMenuItem::about(app, None, None)?,
                &PredefinedMenuItem::separator(app)?,
                &stop,
                &home,
                &reload,
                &PredefinedMenuItem::separator(app)?,
                &PredefinedMenuItem::quit(app, None)?,
            ])?;
            let edit_menu = Submenu::with_items(app, "Edit", true, &[
                &PredefinedMenuItem::undo(app, None)?,
                &PredefinedMenuItem::redo(app, None)?,
                &PredefinedMenuItem::separator(app)?,
                &PredefinedMenuItem::cut(app, None)?,
                &PredefinedMenuItem::copy(app, None)?,
                &PredefinedMenuItem::paste(app, None)?,
                &PredefinedMenuItem::select_all(app, None)?,
            ])?;
            app.set_menu(Menu::with_items(app, &[&app_menu, &edit_menu])?)?;
            app.on_menu_event(|app, event| match event.id().as_ref() {
                "stop-all" => {
                    let _ = stop_all(app.clone(), Some("menu".into()));
                }
                "home" => {
                    if let Some(win) = app.get_webview_window("main") {
                        let _ = win.eval("location.hash = '#/'");
                        let _ = win.set_focus();
                    }
                }
                "reload" => {
                    if let Some(win) = app.get_webview_window("main") {
                        let _ = win.eval("location.reload()");
                    }
                }
                _ => {}
            });
            WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .title("Armature Studio")
                .inner_size(1440.0, 920.0)
                .min_inner_size(960.0, 640.0)
                .initialization_script("window.__ARMATURE_DESKTOP__ = true;")
                .build()?;
            if let Err(e) = start_service(app.handle()) {
                if let Some(win) = app.get_webview_window("main") {
                    let text = serde_json::to_string(&e).unwrap();
                    let _ = win.eval(&format!("window.bootError && window.bootError({text})"));
                }
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building Armature Studio");
    app.run(|handle, event| {
        if let RunEvent::Exit = event {
            stop_service(handle);
        }
    });
}
