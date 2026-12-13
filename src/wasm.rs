//! Browser WebSocket client transport (the `tokio-tungstenite`
//! alternative for wasm targets).
//!
//! Wraps `web_sys::WebSocket` with the same [`Frame`] model the kit uses
//! everywhere: text and binary frames in, an async receiver out. The
//! callbacks are kept alive by the client (no `Closure::forget` leaks).
//!
//! wasm is single-threaded and `JsValue`/`Closure` are `!Send`: the
//! client fits `Executor::block_on` (no `Send` bound) but not
//! `Handle::spawn` (which requires `Send`) until exec-core grows an
//! owned-local task flavor.
#![cfg(target_family = "wasm")]

use tokio::sync::{mpsc, oneshot};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_sys::{BinaryType, MessageEvent, WebSocket};

use crate::codec::Frame;
use crate::error::WsError;

/// A connected browser WebSocket speaking ws-kit [`Frame`]s.
pub struct WsClient {
    socket: WebSocket,
    incoming: mpsc::UnboundedReceiver<Result<Frame, WsError>>,
    // Kept alive for the socket's lifetime: dropping them detaches the
    // handlers, so they must live exactly as long as the socket.
    _on_message: Closure<dyn FnMut(MessageEvent)>,
    _on_error: Closure<dyn FnMut(web_sys::ErrorEvent)>,
    _on_close: Closure<dyn FnMut(web_sys::CloseEvent)>,
}

impl std::fmt::Debug for WsClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WsClient")
            .field("url", &self.socket.url())
            .field("ready_state", &self.socket.ready_state())
            .finish()
    }
}

impl WsClient {
    /// Connects to `url` (e.g. `ws://127.0.0.1:8080/chat`) and resolves
    /// once the socket is open.
    ///
    /// # Errors
    /// Invalid URL, constructor failure, or the socket never opening.
    pub async fn connect(url: &str) -> Result<Self, WsError> {
        let socket = WebSocket::new(url).map_err(js_err)?;
        socket.set_binary_type(BinaryType::Arraybuffer);

        let (tx, incoming) = mpsc::unbounded_channel();
        let tx_message = tx.clone();
        let on_message = Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
            let _ = tx_message.send(decode_payload(event.data()));
        });
        socket.set_onmessage(Some(on_message.as_ref().unchecked_ref()));

        let tx_error = tx.clone();
        let on_error = Closure::<dyn FnMut(web_sys::ErrorEvent)>::new(move |_event| {
            let _ = tx_error.send(Err(WsError::Wasm("socket error".into())));
        });
        socket.set_onerror(Some(on_error.as_ref().unchecked_ref()));

        let on_close = Closure::<dyn FnMut(web_sys::CloseEvent)>::new(move |_event| {
            let _ = tx.send(Err(WsError::Wasm("socket closed".into())));
        });
        socket.set_onclose(Some(on_close.as_ref().unchecked_ref()));

        wait_open(&socket).await?;

        Ok(Self {
            socket,
            incoming,
            _on_message: on_message,
            _on_error: on_error,
            _on_close: on_close,
        })
    }

    /// The socket URL.
    #[must_use]
    pub fn url(&self) -> String {
        self.socket.url()
    }

    /// Sends one frame (text as a JS string, binary as a byte array).
    ///
    /// # Errors
    /// Socket not open, or the browser rejects the send (buffer full).
    pub fn send(&self, frame: Frame) -> Result<(), WsError> {
        match frame {
            Frame::Text(text) => self.socket.send_with_str(&text),
            Frame::Binary(bytes) => self.socket.send_with_u8_array(&bytes),
        }
        .map_err(js_err)
    }

    /// Receives the next frame; `None` once the channel is closed, and
    /// `Some(Err(..))` on socket error/close.
    pub async fn recv(&mut self) -> Option<Result<Frame, WsError>> {
        self.incoming.recv().await
    }

    /// Closes the socket (the handlers detach on drop).
    pub fn close(self) {
        let _ = self.socket.close();
    }
}

fn js_err(value: JsValue) -> WsError {
    let text = value
        .as_string()
        .unwrap_or_else(|| format!("{value:?}"));
    WsError::Wasm(text)
}

/// Converts a `web_sys` WebSocket message payload (string or
/// ArrayBuffer) into the kit's [`Frame`].
///
/// # Errors
/// Payload is neither a JS string nor an ArrayBuffer.
pub fn decode_payload(data: JsValue) -> Result<Frame, WsError> {
    if let Some(text) = data.as_string() {
        return Ok(Frame::Text(text));
    }
    if let Some(array) = data.dyn_ref::<js_sys::ArrayBuffer>() {
        let bytes = js_sys::Uint8Array::new(array).to_vec();
        return Ok(Frame::binary(bytes));
    }
    Err(WsError::Wasm("unsupported WebSocket payload".into()))
}

async fn wait_open(socket: &WebSocket) -> Result<(), WsError> {
    let (tx, rx) = oneshot::channel();
    let mut sender = Some(tx);
    let on_open = Closure::<dyn FnMut()>::new(move || {
        if let Some(tx) = sender.take() {
            let _ = tx.send(());
        }
    });
    socket.set_onopen(Some(on_open.as_ref().unchecked_ref()));
    let opened = rx.await;
    socket.set_onopen(None);
    drop(on_open);
    opened.map_err(|_| WsError::Wasm("socket never opened".into()))
}

