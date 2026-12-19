//! A server that never listens. `--exit-now` exits at once with status 3.

fn main() {
    if toys::flag("--exit-now") {
        eprintln!("toy-silent: giving up before listening");
        std::process::exit(3);
    }
    toys::record_pid(&std::process::id().to_string());
    std::thread::sleep(std::time::Duration::from_secs(120));
}
