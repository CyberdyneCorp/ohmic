//! Reserved words and what some of them mean.

use crate::tree::{Gate, NetKind, Strength, Timescale};

/// The reserved words of IEEE 1364-2005, annex B, and `wreal` of Verilog-AMS.
const RESERVED: &str = "always and assign automatic begin buf bufif0 bufif1 case casex casez cell cmos \
    config deassign default defparam design disable edge else end endcase endconfig endfunction \
    endgenerate endmodule endprimitive endspecify endtable endtask event for force forever fork \
    function generate genvar highz0 highz1 if ifnone incdir include initial inout input instance \
    integer join large liblist library localparam macromodule medium module nand negedge nmos nor \
    noshowcancelled not notif0 notif1 or output parameter pmos posedge primitive pull0 pull1 \
    pulldown pullup pulsestyle_onevent pulsestyle_ondetect rcmos real realtime reg release repeat \
    rnmos rpmos rtran rtranif0 rtranif1 scalared showcancelled signed small specify specparam \
    strong0 strong1 supply0 supply1 table task time tran tranif0 tranif1 tri tri0 tri1 triand trior \
    trireg unsigned use uwire vectored wait wand weak0 weak1 while wire wor wreal xnor xor";

pub(super) fn is_reserved(word: &str) -> bool {
    RESERVED.split(' ').any(|reserved| reserved == word)
}

/// The words that IEEE 1800-2017, annex B, adds to those of Verilog. `wreal` is no word there.
const SYSTEM_WORDS: &str = "accept_on alias always_comb always_ff always_latch assert assume before \
    bind bins binsof bit break byte chandle checker class clocking const constraint context continue \
    cover covergroup coverpoint cross dist do endchecker endclass endclocking endgroup endinterface \
    endpackage endprogram endproperty endsequence enum eventually expect export extends extern final \
    first_match foreach forkjoin global iff ignore_bins illegal_bins implements implies import inside \
    int interconnect interface intersect join_any join_none let local logic longint matches modport \
    nettype new nexttime null package packed priority program property protected pure rand randc \
    randcase randsequence ref reject_on restrict return s_always s_eventually s_nexttime s_until \
    s_until_with sequence shortint shortreal soft solve static string strong struct super \
    sync_accept_on sync_reject_on tagged this throughout timeprecision timeunit type typedef union \
    unique unique0 until until_with untyped var virtual void wait_order weak wildcard with within";

/// Whether SystemVerilog reserves a word.
pub(super) fn is_system_word(word: &str) -> bool {
    word != "wreal" && is_reserved(word) || SYSTEM_WORDS.split(' ').any(|known| known == word)
}

pub(super) fn net(word: &str) -> Option<NetKind> {
    Some(match word {
        "wire" | "tri" => NetKind::Wire,
        "wand" | "triand" => NetKind::And,
        "wor" | "trior" => NetKind::Or,
        "tri0" => NetKind::Pulled(false),
        "tri1" => NetKind::Pulled(true),
        "supply0" => NetKind::Supply(false),
        "supply1" => NetKind::Supply(true),
        "uwire" => NetKind::Single,
        "trireg" => NetKind::Stored(Strength::Medium),
        "wreal" => NetKind::Real,
        _ => return None,
    })
}

pub(super) fn gate(word: &str) -> Option<Gate> {
    Some(match word {
        "and" => Gate::And(false),
        "nand" => Gate::And(true),
        "or" => Gate::Or(false),
        "nor" => Gate::Or(true),
        "xor" => Gate::Xor(false),
        "xnor" => Gate::Xor(true),
        "buf" => Gate::Buffer(false),
        "not" => Gate::Buffer(true),
        "bufif0" => Gate::Switched { active: false, inverts: false },
        "bufif1" => Gate::Switched { active: true, inverts: false },
        "notif0" => Gate::Switched { active: false, inverts: true },
        "notif1" => Gate::Switched { active: true, inverts: true },
        "nmos" => Gate::Switch(Some(true), false),
        "pmos" => Gate::Switch(Some(false), false),
        "cmos" => Gate::Switch(None, false),
        "rnmos" => Gate::Switch(Some(true), true),
        "rpmos" => Gate::Switch(Some(false), true),
        "rcmos" => Gate::Switch(None, true),
        "tran" => Gate::Tie(None, false),
        "tranif0" => Gate::Tie(Some(false), false),
        "tranif1" => Gate::Tie(Some(true), false),
        "rtran" => Gate::Tie(None, true),
        "rtranif0" => Gate::Tie(Some(false), true),
        "rtranif1" => Gate::Tie(Some(true), true),
        "pullup" => Gate::Pull(true),
        "pulldown" => Gate::Pull(false),
        _ => return None,
    })
}

/// The strength that a word stands for, and the level it is for.
pub(super) fn strength(word: &str) -> Option<(Strength, bool)> {
    let strength = match word.get(..word.len().checked_sub(1)?)? {
        "supply" => Strength::Supply,
        "strong" => Strength::Strong,
        "pull" => Strength::Pull,
        "weak" => Strength::Weak,
        "highz" => Strength::Open,
        _ => return None,
    };
    match word.as_bytes().last() {
        Some(b'0') => Some((strength, false)),
        Some(b'1') => Some((strength, true)),
        _ => None,
    }
}

/// Reads `1ns/1ps`.
pub(super) fn scale(text: &str) -> Option<Timescale> {
    let (unit, precision) = text.split_once('/')?;
    let (unit, precision) = (power(unit)?, power(precision)?);
    (precision <= unit).then_some(Timescale { unit, precision })
}

/// The power of ten of a time such as `100ps`.
pub(super) fn power(text: &str) -> Option<i32> {
    let digits = text.trim_end_matches(|letter: char| letter.is_ascii_alphabetic());
    let count = match digits {
        "1" => 0,
        "10" => 1,
        "100" => 2,
        _ => return None,
    };
    let units = ["s", "ms", "us", "ns", "ps", "fs"];
    let place = units.iter().position(|unit| *unit == &text[digits.len()..])?;
    Some(count - 3 * place as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timescale_is_two_powers_of_ten() {
        assert_eq!(scale("10ns/100ps"), Some(Timescale { unit: -8, precision: -10 }));
        assert_eq!(scale("1s/1fs"), Some(Timescale { unit: 0, precision: -15 }));
        for wrong in ["1ps/1ns", "2ns/1ps", "1ns", "1n/1p", ""] {
            assert_eq!(scale(wrong), None, "{wrong}");
        }
    }
}
