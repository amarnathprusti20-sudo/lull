//! Engine layer. Every WebView2 call lives here so another backend
//! (for example WebKitGTK on Linux) can be added later behind the same API.

use std::{path::PathBuf, sync::mpsc};

use webview2_com::{
    CoTaskMemPWSTR, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler,
    Microsoft::Web::WebView2::Win32::{
        CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2, ICoreWebView2Controller,
        ICoreWebView2Environment,
    },
};
use windows::{
    Win32::{
        Foundation::{E_POINTER, HWND, RECT},
        UI::WindowsAndMessaging::GetClientRect,
    },
    core::{Error, HSTRING, Result},
};

/// One shared WebView2 environment, so every tab shares one set of browser processes.
pub struct Engine {
    env: ICoreWebView2Environment,
}

/// One browser tab: a WebView2 controller hosted in a parent window.
pub struct Tab {
    controller: ICoreWebView2Controller,
    webview: ICoreWebView2,
}

fn to_win(e: webview2_com::Error) -> Error {
    match e {
        webview2_com::Error::WindowsError(e) => e,
        other => Error::new(E_POINTER, format!("{other:?}")),
    }
}

/// `%LOCALAPPDATA%\Lull\WebView2`: profile data stays out of the exe folder.
fn user_data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("Lull").join("WebView2")
}

impl Engine {
    pub fn new() -> Result<Self> {
        let data_dir = user_data_dir();
        let _ = std::fs::create_dir_all(&data_dir);
        let data_dir = HSTRING::from(data_dir.as_os_str());

        let (tx, rx) = mpsc::channel();
        CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| unsafe {
                CreateCoreWebView2EnvironmentWithOptions(None, &data_dir, None, &handler)
                    .map_err(webview2_com::Error::WindowsError)
            }),
            Box::new(move |hr, env| {
                hr?;
                tx.send(env.ok_or_else(|| Error::from(E_POINTER)))
                    .expect("send environment");
                Ok(())
            }),
        )
        .map_err(to_win)?;

        let env = rx.recv().map_err(|_| Error::from(E_POINTER))??;
        Ok(Self { env })
    }

    pub fn create_tab(&self, parent: HWND) -> Result<Tab> {
        let env = self.env.clone();
        let (tx, rx) = mpsc::channel();
        CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| unsafe {
                env.CreateCoreWebView2Controller(parent, &handler)
                    .map_err(webview2_com::Error::WindowsError)
            }),
            Box::new(move |hr, controller| {
                hr?;
                tx.send(controller.ok_or_else(|| Error::from(E_POINTER)))
                    .expect("send controller");
                Ok(())
            }),
        )
        .map_err(to_win)?;

        let controller = rx.recv().map_err(|_| Error::from(E_POINTER))??;
        let webview = unsafe {
            controller.SetIsVisible(true)?;
            controller.CoreWebView2()?
        };
        Ok(Tab { controller, webview })
    }
}

impl Tab {
    pub fn navigate(&self, url: &str) -> Result<()> {
        let url = CoTaskMemPWSTR::from(url);
        unsafe { self.webview.Navigate(*url.as_ref().as_pcwstr()) }
    }

    /// Resize the tab to fill its parent's client area.
    pub fn fit_to(&self, parent: HWND) -> Result<()> {
        let mut rect = RECT::default();
        unsafe {
            GetClientRect(parent, &mut rect)?;
            self.controller.SetBounds(rect)
        }
    }
}

impl Drop for Tab {
    fn drop(&mut self) {
        unsafe {
            let _ = self.controller.Close();
        }
    }
}
