use clap::Parser;

fn main() {
    let cli = lore::Cli::parse();
    if let Err(e) = lore::run(cli) {
        eprintln!("lore: {e}");
        std::process::exit(1);
    }
}
