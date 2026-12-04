mod source {
    pub struct Store;
    pub struct AsyncStore;
}

#[ambisync::ambisync(sync(types("Async{}")))]
use source::AsyncStore as Handle;

fn main() {}
