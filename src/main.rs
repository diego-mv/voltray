mod domain;
mod sources;

fn main() {
    let start = std::time::Instant::now();
    for r in sources::poll() {
        println!("{r:?}");
    }
    println!("polled in {:?}", start.elapsed());
}
