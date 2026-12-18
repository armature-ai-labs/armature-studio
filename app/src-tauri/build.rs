fn main() {
    // Declare the app's own commands so each window's capability can allow exactly the ones it needs.
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(&["stop_all", "stop_duck", "open_ducks", "open_duck"])),
    )
    .expect("failed to run tauri-build");
}
