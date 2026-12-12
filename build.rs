//! Windows resources: exe icon + version metadata.

fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");
    let mut res = winres::WindowsResource::new();
    res.set_icon("assets/app.ico");
    res.set("ProductName", "Power Scheduler");
    res.set("FileDescription", "Power Scheduler");
    res.set("OriginalFilename", "PowerScheduler.exe");
    if let Err(e) = res.compile() {
        println!("cargo:warning=winres failed ({e}); continuing without embedded resources");
    }
}
