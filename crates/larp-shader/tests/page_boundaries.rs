#![cfg(feature = "host")]

#[path = "page_boundaries/dispatch.rs"]
mod dispatch;

#[path = "page_boundaries/dxil.rs"]
mod dxil;

#[path = "page_boundaries/native_compare.rs"]
mod native_compare;
