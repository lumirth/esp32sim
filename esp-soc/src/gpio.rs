//! Board GPIO input delivery shared by the chip buses.
use crate::board::BoardModel;
use esp_periph::Gpio;

#[inline(always)]
pub fn release_and_report(gpio: &mut Gpio, events: &mut Option<Vec<(u64, u8, bool)>>, cycle: u64, pin: u8) -> bool {
    // Trace the wire, even when the peripheral input is filtered or disabled.
    let Some(events) = events else { return gpio.release_input(pin); };
    let before = gpio.pad_levels();
    let changed = gpio.release_input(pin);
    let after = gpio.pad_levels();
    if before!=after { events.push((cycle, pin, after&(1<<pin)!=0)); }
    changed
}

#[inline(always)]
pub fn deliver_board_inputs(board: &mut dyn BoardModel, gpio: &mut Gpio, events: &mut Option<Vec<(u64, u8, bool)>>, cycle: u64) -> bool {
    board.advance_to(cycle);
    drain_board_inputs(board, gpio, events, cycle)
}

/// Deliver the edges and releases of a board already advanced to `cycle`.
#[inline(always)]
pub fn drain_board_inputs(board: &mut dyn BoardModel, gpio: &mut Gpio, events: &mut Option<Vec<(u64, u8, bool)>>, cycle: u64) -> bool {
    let mut changed = false;
    for edge in board.take_edges() {
        changed |= gpio.set_input(edge.pin, edge.level);
        if let Some(events) = events { events.push((edge.cycle, edge.pin, edge.level)); }
    }
    for pin in board.released_inputs() { changed |= release_and_report(gpio, events, cycle, pin); }
    changed
}
