fn main() {
    if let Err(e) = slint_build::compile("ui/app.slint") {
        panic!("{e}");
    }
}
