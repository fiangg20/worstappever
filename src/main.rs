#![windows_subsystem = "windows"]

mod innertube;
mod parse;

use std::borrow::Cow;
use std::path::PathBuf;
use std::thread;

use serde_json::{Value, json};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
use tao::window::{Fullscreen, Icon, Window, WindowBuilder};
use wry::http::{Request, Response};
use wry::{NewWindowResponse, PageLoadEvent, WebContext, WebView, WebViewBuilder};

use innertube::Cookies;

#[cfg(windows)]
const APP_URL: &str = "https://app.localhost/";
#[cfg(not(windows))]
const APP_URL: &str = "app://localhost/";

const SIGN_IN_URL: &str = "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fwww.youtube.com%2Fsignin%3Faction_handle_signin%3Dtrue%26app%3Ddesktop%26next%3Dhttps%253A%252F%252Fwww.youtube.com%252F";

enum UserEvent {
    Ipc(String),
    Reply(u64, Result<Value, String>),
    LoginPage,
}

fn data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("Tayang")
}

fn icon() -> Option<Icon> {
    Icon::from_rgba(include_bytes!("../assets/icon.rgba").to_vec(), 64, 64).ok()
}

fn asset(request: Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let (status, kind, body): (u16, &str, &'static [u8]) = match request.uri().path() {
        "/" | "/index.html" => (200, "text/html; charset=utf-8", include_bytes!("../ui/index.html")),
        "/app.css" => (200, "text/css; charset=utf-8", include_bytes!("../ui/app.css")),
        "/app.js" => (200, "text/javascript; charset=utf-8", include_bytes!("../ui/app.js")),
        _ => (404, "text/plain", b"Not found"),
    };
    let mut response = Response::new(Cow::Borrowed(body));
    *response.status_mut() = wry::http::StatusCode::from_u16(status).unwrap_or_default();
    if let Ok(value) = kind.parse() {
        response.headers_mut().insert(wry::http::header::CONTENT_TYPE, value);
    }
    response
}

fn open_external(url: &str) {
    if !url.starts_with("https://") {
        return;
    }
    #[cfg(windows)]
    let _ = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn();
    #[cfg(not(windows))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

#[cfg(not(target_os = "linux"))]
fn attach(builder: WebViewBuilder<'_>, window: &Window) -> wry::Result<WebView> {
    builder.build(window)
}

#[cfg(target_os = "linux")]
fn attach(builder: WebViewBuilder<'_>, window: &Window) -> wry::Result<WebView> {
    use tao::platform::unix::WindowExtUnix;
    use wry::WebViewBuilderExtUnix;
    match window.default_vbox() {
        Some(container) => builder.build_gtk(container),
        None => builder.build(window),
    }
}

fn main_view(context: &mut WebContext, window: &Window, proxy: EventLoopProxy<UserEvent>) -> wry::Result<WebView> {
    let builder = WebViewBuilder::new_with_web_context(context)
        .with_custom_protocol("app".into(), |_, request| asset(request))
        .with_ipc_handler(move |request: Request<String>| {
            if request.uri().to_string().starts_with(APP_URL) {
                let _ = proxy.send_event(UserEvent::Ipc(request.into_body()));
            }
        })
        .with_navigation_handler(|url| url.starts_with(APP_URL))
        .with_new_window_req_handler(|url, _| {
            open_external(&url);
            NewWindowResponse::Deny
        })
        .with_background_color((15, 18, 22, 255))
        .with_url(APP_URL);
    #[cfg(windows)]
    let builder = {
        use wry::WebViewBuilderExtWindows;
        builder.with_https_scheme(true)
    };
    attach(builder, window)
}

fn login_view(
    target: &EventLoopWindowTarget<UserEvent>,
    context: &mut WebContext,
    proxy: EventLoopProxy<UserEvent>,
) -> Result<(WebView, Window), String> {
    let window = WindowBuilder::new()
        .with_title("Sign in with Google")
        .with_window_icon(icon())
        .with_inner_size(LogicalSize::new(520.0, 700.0))
        .build(target)
        .map_err(|e| e.to_string())?;
    let builder = WebViewBuilder::new_with_web_context(context)
        .with_on_page_load_handler(move |event, url| {
            if matches!(event, PageLoadEvent::Finished) && url.starts_with("https://www.youtube.com/") {
                let _ = proxy.send_event(UserEvent::LoginPage);
            }
        })
        .with_url(SIGN_IN_URL);
    let view = attach(builder, &window).map_err(|e| e.to_string())?;
    Ok((view, window))
}

fn cookies(view: &WebView) -> Cookies {
    Cookies(
        view.cookies_for_url("https://www.youtube.com/")
            .unwrap_or_default()
            .iter()
            .map(|c| (c.name().to_string(), c.value().to_string()))
            .collect(),
    )
}

fn script(view: &WebView, call: &str, args: &[Value]) {
    let args = args.iter().map(Value::to_string).collect::<Vec<_>>().join(",");
    let _ = view.evaluate_script(&format!("window.tayang && window.tayang.{call}({args})"));
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let window = WindowBuilder::new()
        .with_title("Tayang")
        .with_window_icon(icon())
        .with_inner_size(LogicalSize::new(1280.0, 800.0))
        .with_min_inner_size(LogicalSize::new(760.0, 520.0))
        .build(&event_loop)?;
    let mut context = WebContext::new(Some(data_dir().join("webview")));
    let view = main_view(&mut context, &window, proxy.clone())?;
    let mut login: Option<(WebView, Window)> = None;

    event_loop.run(move |event, target, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, window_id, .. } => {
                if window_id == window.id() {
                    *control_flow = ControlFlow::Exit;
                } else {
                    login = None;
                }
            }
            Event::UserEvent(UserEvent::Reply(id, result)) => match result {
                Ok(data) => script(&view, "reply", &[json!(id), data, Value::Null]),
                Err(error) => script(&view, "reply", &[json!(id), Value::Null, json!(error)]),
            },
            Event::UserEvent(UserEvent::LoginPage) => {
                if login.as_ref().is_some_and(|(v, _)| cookies(v).signed_in()) {
                    login = None;
                    script(&view, "accountChanged", &[]);
                }
            }
            Event::UserEvent(UserEvent::Ipc(body)) => {
                let Ok(message) = serde_json::from_str::<Value>(&body) else {
                    return;
                };
                let id = message["id"].as_u64().unwrap_or(0);
                let method = message["method"].as_str().unwrap_or_default().to_string();
                let params = message["params"].clone();
                match method.as_str() {
                    "signIn" => match &login {
                        Some((_, existing)) => existing.set_focus(),
                        None => match login_view(target, &mut context, proxy.clone()) {
                            Ok(pair) => login = Some(pair),
                            Err(error) => script(&view, "toast", &[json!(format!("Could not open sign-in: {error}"))]),
                        },
                    },
                    "signOut" => {
                        for cookie in view.cookies().unwrap_or_default() {
                            let _ = view.delete_cookie(&cookie);
                        }
                        let _ = view.clear_all_browsing_data();
                        script(&view, "accountChanged", &[]);
                    }
                    "fullscreen" => {
                        let on = params["on"].as_bool() == Some(true);
                        window.set_fullscreen(on.then(|| Fullscreen::Borderless(None)));
                    }
                    "openInBrowser" => {
                        if let Some(video) = params["id"].as_str() {
                            let safe: String = video.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).collect();
                            open_external(&format!("https://www.youtube.com/watch?v={safe}"));
                        }
                    }
                    _ => {
                        let jar = cookies(&view);
                        let proxy = proxy.clone();
                        thread::spawn(move || {
                            let result = innertube::run(&method, &params, &jar);
                            let _ = proxy.send_event(UserEvent::Reply(id, result));
                        });
                    }
                }
            }
            _ => {}
        }
    });
}
