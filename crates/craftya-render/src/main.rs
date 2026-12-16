fn main() {
    if let Err(e) = pollster::block_on(craftya_render::run_app()) {
        eprintln!("craftya hatası: {e}");
        std::process::exit(1);
    }
}
