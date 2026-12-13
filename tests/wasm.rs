//! Browser WebSocket transport: payload mapping under Node (no server
//! needed; the socket itself needs a browser harness).
#![cfg(target_family = "wasm")]

use wasm_bindgen::JsValue;
use wasm_bindgen_test::wasm_bindgen_test;
use ws_kit::codec::Frame;
use ws_kit::wasm::decode_payload;

#[wasm_bindgen_test]
fn decode_text_payload() {
    let frame = decode_payload(JsValue::from_str("hello")).expect("text decodes");
    assert_eq!(frame, Frame::Text("hello".into()));
}

#[wasm_bindgen_test]
fn decode_binary_payload() {
    let bytes = js_sys::Uint8Array::from(&[1u8, 2, 3][..]);
    let frame = decode_payload(bytes.buffer().into()).expect("binary decodes");
    assert!(matches!(frame, Frame::Binary(ref b) if b.as_ref() == [1u8, 2, 3]));
}

#[wasm_bindgen_test]
fn decode_rejects_other_payloads() {
    let err = decode_payload(JsValue::from(7)).expect_err("numbers are not frames");
    assert!(format!("{err}").contains("unsupported"));
}
