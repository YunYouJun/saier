use std::io;

fn main() -> io::Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    saier_merch_mcp::serve_stdio(stdin.lock(), stdout.lock())
}
