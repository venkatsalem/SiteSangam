//! Small wrappers for the DevTools protocol, which reaches things WebView2 has no API for.

use serde_json::Value;
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;
use webview2_com::{
    take_pwstr, CallDevToolsProtocolMethodCompletedHandler,
    DevToolsProtocolEventReceivedEventHandler,
};
use windows_core::{HSTRING, PWSTR};

/// Calls a DevTools method. `done` receives the result, or `None` if the call failed.
pub fn call(
    webview: &ICoreWebView2,
    method: &str,
    params: &Value,
    done: impl FnOnce(Option<Value>) + 'static,
) -> windows_core::Result<()> {
    unsafe {
        webview.CallDevToolsProtocolMethod(
            &HSTRING::from(method),
            &HSTRING::from(params.to_string()),
            &CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |status, json| {
                done(status.ok().and_then(|()| serde_json::from_str(&json).ok()));
                Ok(())
            })),
        )
    }
}

/// Runs `handler` for every DevTools event with this name. The event's domain still has to be
/// enabled with `call`.
pub fn on_event(
    webview: &ICoreWebView2,
    name: &str,
    handler: impl Fn(&ICoreWebView2, Value) + 'static,
) -> windows_core::Result<()> {
    unsafe {
        let receiver = webview.GetDevToolsProtocolEventReceiver(&HSTRING::from(name))?;
        let mut token = 0;
        receiver.add_DevToolsProtocolEventReceived(
            &DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |sender, args| {
                let (Some(sender), Some(args)) = (sender, args) else {
                    return Ok(());
                };
                let mut raw = PWSTR::null();
                args.ParameterObjectAsJson(&mut raw)?;
                if let Ok(params) = serde_json::from_str(&take_pwstr(raw)) {
                    handler(&sender, params);
                }
                Ok(())
            })),
            &mut token,
        )
    }
}
