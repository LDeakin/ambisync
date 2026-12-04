mod source {
    pub struct Store;
}

#[ambisync::ambisync(sync(types("Async{}")))]
use source::Store;

fn main() {}
