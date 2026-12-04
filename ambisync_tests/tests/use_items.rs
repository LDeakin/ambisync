//! `#[ambisync] use`: names the sync tables rename are imported once per variant, other names once for both.

#![allow(dead_code)]

mod source {
    pub struct Store(pub u32);
    pub struct AsyncStore(pub u32);

    pub fn read(store: &Store) -> u32 {
        store.0
    }
    pub async fn async_read(store: &AsyncStore) -> u32 {
        store.0
    }

    pub const SCALE: u32 = 10;

    pub trait Load {
        fn load(&self) -> u32;
    }
    pub trait AsyncLoad {
        async fn load(&self) -> u32;
    }
    impl Load for Store {
        fn load(&self) -> u32 {
            self.0 * SCALE
        }
    }
    impl AsyncLoad for AsyncStore {
        async fn load(&self) -> u32 {
            self.0 * SCALE
        }
    }
}

#[ambisync::scope(sync(fns("async_{}"), types("Async{}")), async(feature = "async"))]
mod reexports {
    /// Re-exports [`AsyncStore`] and [`async_read`].
    #[ambisync]
    pub use super::source::{async_read, AsyncStore, SCALE};
}

mod aliases {
    use ambisync::ambisync;

    // An alias renamed by the tables, and an anonymous trait import.
    #[ambisync(sync(types("Async{}")), async(feature = "async"))]
    use super::source::{AsyncLoad as _, AsyncStore as AsyncAliased};

    #[ambisync(sync(fns("async_{}"), types("Async{}")), async(feature = "async"))]
    pub async fn async_load(value: u32) -> u32 {
        let store = AsyncAliased(value);
        store.load().await
    }
}

mod gated {
    // With both variants gated, the shared `SCALE` is imported under either feature.
    #[ambisync::ambisync(
        sync(feature = "sync", fns("async_{}"), types("Async{}")),
        async(feature = "async")
    )]
    pub use super::source::{async_read, AsyncStore, SCALE};
}

#[test]
fn sync_names_are_imported() {
    assert_eq!(reexports::read(&reexports::Store(1)), 1);
    assert_eq!(reexports::SCALE, 10);
    assert_eq!(aliases::load(2), 20);
    #[cfg(feature = "sync")]
    assert_eq!(gated::read(&gated::Store(3)), 3 * gated::SCALE / 10);
}

#[cfg(feature = "async")]
#[tokio::test]
async fn async_names_are_imported() {
    assert_eq!(reexports::async_read(&reexports::AsyncStore(1)).await, 1);
    assert_eq!(aliases::async_load(2).await, 20);
    assert_eq!(
        gated::async_read(&gated::AsyncStore(3)).await,
        3 * gated::SCALE / 10
    );
}
