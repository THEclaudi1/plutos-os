//! `/usr/bin/pikko-install`: the installer's command line (plan Task 30A).
//! All of it lives in `pikko_install::cli`; see there for the contract.

fn main() {
    std::process::exit(pikko_install::cli::main());
}
