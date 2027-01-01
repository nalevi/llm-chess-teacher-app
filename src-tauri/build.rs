fn main() {
    // Tauri insists on this folder. Without it, `cargo test --workspace` would
    // need the window to be built first. In that case the window stays empty.
    std::fs::create_dir_all("../ui/dist").expect("the repository should be writable");
    tauri_build::build();
}
