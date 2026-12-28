mod monitor;
mod lan;
mod web;

fn main() {
    if let Err(e) = web::serve() {
        eprintln!("TaskRust: {e}");
        std::process::exit(1);
    }
}
