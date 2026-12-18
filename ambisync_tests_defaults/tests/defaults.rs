//! Crate-wide defaults from `[package.metadata.ambisync]`: `sync(fns("async_{}"), types("Async{} => Sync{}"))` and `async(feature = "async")`.

pub struct SyncStore(u32);
#[cfg(feature = "async")]
pub struct AsyncStore(u32);

impl SyncStore {
    fn get(&self) -> u32 {
        self.0
    }
}

#[cfg(feature = "async")]
impl AsyncStore {
    async fn get(&self) -> u32 {
        self.0
    }
}

/// A bare attribute uses the crate-wide defaults.
#[ambisync::ambisync]
async fn async_read(store: &AsyncStore) -> u32 {
    store.get().await
}

/// Item options take precedence over, and add to, the crate-wide defaults.
#[ambisync::ambisync(sync(fns(async_read_twice => read_twice_blocking)))]
async fn async_read_twice(store: &AsyncStore) -> u32 {
    async_read(store).await * 2
}

/// A non-async function is renamed and substituted.
#[ambisync::ambisync]
fn async_new_store(value: u32) -> AsyncStore {
    AsyncStore(value)
}

#[ambisync::scope(sync(fns("{}_async")))]
mod scoped {
    // A glob, as only one of each name pair exists with `async` off.
    use super::*;

    /// Scope defaults combine with the crate-wide defaults.
    #[ambisync]
    pub async fn read_plus_one_async(store: &AsyncStore) -> u32 {
        async_read(store).await + 1
    }
}

#[ambisync::test(sync(fns(async_read_twice => read_twice_blocking, "{}_async")))]
async fn async_defaults_apply() {
    let store = ambisync::alt!(sync => SyncStore(3), async => AsyncStore(3));
    assert_eq!(async_read(&store).await, 3);
    assert_eq!(async_read_twice(&store).await, 6);
    assert_eq!(scoped::read_plus_one_async(&store).await, 4);
    assert_eq!(async_read(&async_new_store(5)).await, 5);
}

#[test]
fn sync_names_follow_the_defaults() {
    assert_eq!(read(&SyncStore(1)), 1);
    assert_eq!(read_twice_blocking(&SyncStore(1)), 2);
    assert_eq!(scoped::read_plus_one(&SyncStore(1)), 2);
    assert_eq!(read(&new_store(5)), 5);
}
