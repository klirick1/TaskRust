mod monitor;
mod pressure;
mod lan;
mod devices;
mod web;

fn main() {
    if let Err(e) = web::serve() {
        eprintln!("TaskRust: {e}");
        std::process::exit(1);
    }
}
