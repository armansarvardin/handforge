//! The `handforge` binary. All logic lives in the `handforge_cli` library.

fn main() -> std::process::ExitCode {
    handforge_cli::run()
}
