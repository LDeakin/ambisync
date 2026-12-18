//! `#[ambisync]` on non-async free functions, which build async values rather than awaiting them.
//! The sync variant is renamed and substituted; there is no asyncness to strip.

#![allow(dead_code)]

use std::sync::Arc;

use ambisync::ambisync;

pub trait SyncDecoder: Send + Sync {
    fn decode(&self) -> u32;
}
#[async_trait::async_trait]
pub trait AsyncDecoder: Send + Sync {
    async fn async_decode(&self) -> u32;
}

pub struct Constant(u32);

impl SyncDecoder for Constant {
    fn decode(&self) -> u32 {
        self.0
    }
}
#[async_trait::async_trait]
impl AsyncDecoder for Constant {
    async fn async_decode(&self) -> u32 {
        self.0
    }
}

pub struct SyncDoubling(Arc<dyn SyncDecoder>);
pub struct AsyncDoubling(Arc<dyn AsyncDecoder>);

impl SyncDecoder for SyncDoubling {
    fn decode(&self) -> u32 {
        self.0.decode() * 2
    }
}
#[async_trait::async_trait]
impl AsyncDecoder for AsyncDoubling {
    async fn async_decode(&self) -> u32 {
        self.0.async_decode().await * 2
    }
}

#[ambisync(
    sync(fns("async_{}"), types("Async{} => Sync{}")),
    async(feature = "async")
)]
pub fn async_doubling(inner: Arc<dyn AsyncDecoder>) -> Arc<dyn AsyncDecoder> {
    Arc::new(AsyncDoubling(inner))
}

/// Calls between non-async functions follow the renames.
#[ambisync(
    sync(fns("async_{}"), types("Async{} => Sync{}")),
    async(feature = "async")
)]
pub fn async_quadrupling(inner: Arc<dyn AsyncDecoder>) -> Arc<dyn AsyncDecoder> {
    async_doubling(async_doubling(inner))
}

#[ambisync(sync(fns("async_{}")), async(feature = "async"))]
#[sync_const]
pub fn async_width() -> u32 {
    4
}

#[ambisync(sync(fns("async_{}")), async(feature = "async"))]
pub const fn async_height() -> u32 {
    3
}

const WIDTH: u32 = width();
const HEIGHT: u32 = height();
#[cfg(feature = "async")]
const ASYNC_HEIGHT: u32 = async_height();

#[ambisync(
    sync(fns("async_{}")),
    async(feature = "async", declaration {
        /// A declared non-async function.
        pub fn async_declared() -> u32;
    }),
)]
fn source_declared() -> u32 {
    5
}

#[ambisync::scope(
    sync(fns("async_{}"), types("Async{} => Sync{}")),
    async(feature = "async")
)]
mod scoped {
    use super::*;

    #[ambisync]
    pub fn async_tripled(value: u32) -> Arc<dyn AsyncDecoder> {
        Arc::new(Constant(value * 3))
    }
}

#[ambisync::test(
    sync(fns("async_{}"), types("Async{} => Sync{}")),
    async(feature = "async")
)]
async fn async_non_async_sources() {
    assert_eq!(
        async_doubling(Arc::new(Constant(3))).async_decode().await,
        6
    );
    assert_eq!(
        async_quadrupling(Arc::new(Constant(3)))
            .async_decode()
            .await,
        12
    );
    assert_eq!(scoped::async_tripled(2).async_decode().await, 6);
    assert_eq!(async_declared(), 5);
}

#[test]
fn sync_names_follow_the_renames() {
    assert_eq!(doubling(Arc::new(Constant(3))).decode(), 6);
    assert_eq!(quadrupling(Arc::new(Constant(3))).decode(), 12);
    assert_eq!(scoped::tripled(2).decode(), 6);
    assert_eq!(declared(), 5);
}

#[test]
fn const_variants() {
    assert_eq!(WIDTH, 4);
    assert_eq!(HEIGHT, 3);
    #[cfg(feature = "async")]
    assert_eq!(ASYNC_HEIGHT, 3);
}
