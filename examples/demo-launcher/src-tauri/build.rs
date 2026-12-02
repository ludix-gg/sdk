// `tauri_build` also links the Windows resource (with the comctl32 v6 application manifest) into
// the test executables, so unlike tauri-plugin-ludix no separate test manifest is needed.
fn main() {
    tauri_build::build();
}
