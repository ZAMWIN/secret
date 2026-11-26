//! Compile the Slint design into Rust at build time.

fn main() {
    slint_build::compile("ui/app.slint").expect("slint build failed");
}
