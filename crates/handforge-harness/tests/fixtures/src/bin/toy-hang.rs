//! A server that accepts connections and never answers. With
//! `--spawn-child` it also starts a `sleep` child in its process group.

fn main() {
    let listener = toys::listen();
    if toys::flag("--spawn-child") {
        let child = std::process::Command::new("sleep")
            .arg("120")
            .spawn()
            .unwrap();
        toys::record_pid(&format!("child {}", child.id()));
    }
    let mut held = Vec::new();
    for stream in listener.incoming().flatten() {
        held.push(stream);
    }
}
