fn main() {
    for a in std::env::args().skip(1) {
        println!("{:?}", snip_core::uri::parse(&a));
    }
}
