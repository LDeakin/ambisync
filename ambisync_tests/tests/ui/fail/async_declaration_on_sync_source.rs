#[ambisync::ambisync(
    sync(name = "value"),
    async(declaration {
        async fn async_value() -> u32;
    }),
)]
fn source() -> u32 {
    1
}

fn main() {}
