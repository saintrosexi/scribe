fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("assets/icon.ico").set("ProductName", "SCRIBE").set("FileDescription", "SCRIBE");
    r.compile().expect("не удалось встроить иконку");
}
