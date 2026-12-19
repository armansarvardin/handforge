//! A multi-mode CLI for the CLI executor tests. The first argument picks the mode.

use std::io::{Read, Write};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest = &args[1.min(args.len())..];
    let mut out = std::io::stdout();
    match args.first().map(String::as_str) {
        Some("echo-args") => println!("{}", rest.join(" ")),
        Some("cat") => {
            let mut buf = Vec::new();
            std::io::stdin().read_to_end(&mut buf).unwrap();
            out.write_all(&buf).unwrap();
        }
        Some("json") => println!("{{ \"b\": [2, 3], \"a\": 1 }}"),
        Some("wrong") => println!("this is not what you expected"),
        Some("lines") => print!("c\nb   \na\n\n"),
        Some("bytes") => out.write_all(&[0x1f, 0x8b, 0x08, 0x00]).unwrap(),
        Some("exit") => {
            eprintln!("toy-cli: exiting with {}", rest[0]);
            std::process::exit(rest[0].parse().unwrap());
        }
        Some("sleep") => {
            std::thread::sleep(std::time::Duration::from_millis(rest[0].parse().unwrap()));
            println!("done");
        }
        Some("write") => std::fs::write(&rest[0], &rest[1]).unwrap(),
        Some("read") => out.write_all(&std::fs::read(&rest[0]).unwrap()).unwrap(),
        Some("env") => println!("{}", std::env::var(&rest[0]).unwrap_or_default()),
        Some("pwd") => println!("{}", std::env::current_dir().unwrap().display()),
        Some("panic") => panic!("toy-cli was asked to panic"),
        Some("spawn-and-hang") => {
            // Records its own pid and a child's, then hangs: for the
            // process-group cleanup test.
            let child = std::process::Command::new("sleep")
                .arg("60")
                .spawn()
                .unwrap();
            let line = format!("{} {}\n", std::process::id(), child.id());
            std::fs::write(&rest[0], line).unwrap();
            std::thread::sleep(std::time::Duration::from_secs(60));
        }
        other => {
            eprintln!("toy-cli: unknown mode {other:?}");
            std::process::exit(2);
        }
    }
}
