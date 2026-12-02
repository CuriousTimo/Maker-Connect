//! On the agent's computer: which scale the port would read (E2), or why none; for finding why
//! the agent says a scale is not connected. `usbscale_check [path]`.

fn main() {
    let port = std::env::args().nth(1);
    match maker_connect_engine::ports::usbscale::port::check(port.as_deref()) {
        Ok(()) => println!("ok: a scale is found and can be read"),
        Err(why) => println!("no scale: {why}"),
    }
}
