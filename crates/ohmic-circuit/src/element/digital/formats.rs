//! The files that fill memories and logic arrays: the hexadecimal object files of
//! Intel (*Hexadecimal Object File Format Specification*, revision A, 1988) and
//! the fuse maps of JEDEC (standard JESD3).

/// Reads the bytes of an Intel hex file into `bytes`, which stay `None` where the
/// file has nothing.
pub(super) fn read_hex(text: &str, bytes: &mut [Option<u8>]) -> Result<(), String> {
    let mut base = 0_usize;
    let mut is_linear = false;
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let wrong = |what: &str| format!("line {}: {what}", index + 1);
        let record = record(line).map_err(wrong)?;
        let [count, high, low, kind, data @ .., _] = &record[..] else {
            return Err(wrong("this record is too short"));
        };
        if usize::from(*count) != data.len() {
            return Err(wrong("the record has another length than it says"));
        }
        let offset = usize::from(u16::from_be_bytes([*high, *low]));
        match (kind, data) {
            (0, data) => {
                for (place, &byte) in data.iter().enumerate() {
                    // Within a segment the address starts again at zero.
                    let within = offset + place;
                    let address = base + if is_linear { within } else { within & 0xffff };
                    let Some(cell) = bytes.get_mut(address) else {
                        let message = format!(
                            "there are data for the address {address:#x}, but the last one is \
                             {:#x}",
                            bytes.len() - 1
                        );
                        return Err(wrong(&message));
                    };
                    *cell = Some(byte);
                }
            }
            (1, []) => return Ok(()),
            (2 | 4, &[high, low]) => {
                is_linear = *kind == 4;
                base =
                    usize::from(u16::from_be_bytes([high, low])) << if is_linear { 16 } else { 4 };
            }
            // Where a program starts.
            (3 | 5, [_, _, _, _]) => {}
            _ => return Err(wrong("there is no such record")),
        }
    }
    Err("the record that ends the file, `:00000001FF`, is missing".to_owned())
}

/// The bytes of a line, whose sum is right.
fn record(line: &str) -> Result<Vec<u8>, &'static str> {
    let digits = line.strip_prefix(':').ok_or("a record begins with `:`")?;
    let digit = |byte: &u8| char::from(*byte).to_digit(16).ok_or("this is not a record");
    let digits = digits.as_bytes().iter().map(digit).collect::<Result<Vec<_>, _>>()?;
    if digits.len() % 2 != 0 {
        return Err("a record has two digits for each byte");
    }
    let bytes: Vec<u8> = digits.chunks(2).map(|pair| (16 * pair[0] + pair[1]) as u8).collect();
    if bytes.iter().fold(0, |sum: u8, byte| sum.wrapping_add(*byte)) != 0 {
        return Err("the check sum is wrong");
    }
    Ok(bytes)
}

/// The fuses of a JEDEC file.
#[derive(Debug, Default)]
pub(super) struct Fuses {
    /// Those that the file names. A blown one is true.
    states: Vec<Option<bool>>,
    /// The state of all others.
    default: Option<bool>,
    /// Whether their sum is another than the file says.
    pub(super) is_doubtful: bool,
}

impl Fuses {
    /// How many there are.
    pub(super) fn len(&self) -> usize {
        self.states.len()
    }

    /// Whether a fuse connects. Without a state it does not.
    pub(super) fn connects(&self, address: usize) -> Option<bool> {
        let state = self.states.get(address)?;
        Some(state.or(self.default) == Some(false))
    }

    /// Reads the fields `QF`, `F`, `L` and `C`. The others are about tests and
    /// programmers. No more than `most` fuses fit.
    pub(super) fn read(text: &str, most: usize) -> Result<Self, String> {
        // Everything is between two control characters, if they are there.
        let text = text.split_once('\u{2}').map_or(text, |(_, text)| text);
        let text = text.split('\u{3}').next().unwrap_or(text);
        // The first field is for people.
        let (_, fields) = text.split_once('*').ok_or("this is no JEDEC file; it has no `*`")?;
        let mut fuses = Self::default();
        let mut sum = None;
        let mut has_size = false;
        for field in fields.split('*').map(str::trim) {
            if let Some(count) = field.strip_prefix("QF") {
                let count = number(count).ok_or_else(|| wrong(field))?;
                if count > most {
                    return Err(format!("it has {count} fuses, but at most {most} are possible"));
                }
                fuses.states = vec![None; count];
                has_size = true;
            } else if let Some(state) = field.strip_prefix('F') {
                fuses.default = Some(state_of(state.trim()).ok_or_else(|| wrong(field))?);
            } else if let Some(list) = field.strip_prefix('L') {
                if !has_size {
                    return Err("the number of fuses, `QF`, does not come first".to_owned());
                }
                fuses.set(list).ok_or_else(|| wrong(field))?;
            } else if let Some(found) = field.strip_prefix('C') {
                let found = u16::from_str_radix(found.trim(), 16).map_err(|_| wrong(field))?;
                sum = Some(found);
            }
        }
        if !has_size {
            return Err("the number of fuses, `QF`, is missing".to_owned());
        }
        fuses.is_doubtful = sum.is_some_and(|sum| sum != 0 && sum != fuses.sum());
        Ok(fuses)
    }

    /// A list of states from an address on. Nothing if it is wrong.
    fn set(&mut self, list: &str) -> Option<()> {
        let end = list.find(char::is_whitespace)?;
        let mut address = number(&list[..end])?;
        for state in list[end..].split_whitespace().flat_map(|word| word.split("")) {
            if !state.is_empty() {
                *self.states.get_mut(address)? = Some(state_of(state)?);
                address += 1;
            }
        }
        Some(())
    }

    /// The sum of the fuses as bytes, the first one of each in the lowest bit.
    fn sum(&self) -> u16 {
        self.states.chunks(8).fold(0, |sum: u16, byte| {
            let bit = |(place, state): (usize, &Option<bool>)| {
                u16::from(state.or(self.default) == Some(true)) << place
            };
            sum.wrapping_add(byte.iter().enumerate().map(bit).sum())
        })
    }
}

fn number(text: &str) -> Option<usize> {
    let text = text.trim();
    text.bytes().all(|byte| byte.is_ascii_digit()).then(|| text.parse().ok()).flatten()
}

fn state_of(text: &str) -> Option<bool> {
    match text {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

fn wrong(field: &str) -> String {
    let start: String = field.chars().take(20).collect();
    format!("the field `{start}` is wrong")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_files_name_their_addresses() {
        let read = |text: &str, size| {
            let mut bytes = vec![None; size];
            read_hex(text, &mut bytes).map(|()| bytes)
        };
        let text = ":0300010001020 3F6\r\n:00000001FF\r\n".replace(' ', "");
        assert_eq!(read(&text, 5), Ok(vec![None, Some(1), Some(2), Some(3), None]));
        assert!(read(&text, 3).unwrap_err().contains("line 1: there are data for the address 0x3"));
        // A segment, then a linear address, which the start of a program follows.
        let far = ":020000021000EC\n:01000000AA55\n:020000040001F9\n:01000100BB43\n\
                   :0400000500000000F7\n:00000001FF\nanything";
        let bytes = read(far, 0x1_0002).unwrap();
        assert_eq!((bytes[0x1_0000], bytes[0x1_0001]), (Some(0xaa), Some(0xbb)));
        // Two bytes from 0xffff on: a linear address goes on, a segment starts again.
        let across = |kind: &str| {
            let text = format!("{kind}\n:02FFFF00AABB9B\n:00000001FF");
            let bytes = read(&text, 0x1_0001).unwrap();
            [0, 0xffff, 0x1_0000].map(|address| bytes[address])
        };
        assert_eq!(across(":020000040000FA"), [None, Some(0xaa), Some(0xbb)]);
        assert_eq!(across(":020000020000FC"), [Some(0xbb), Some(0xaa), None]);
        for (wrong, why) in [
            (":01000000AA54", "check sum"),
            ("01000000AA55", "begins with `:`"),
            (":01000000AA5", "two digits"),
            (":02000000AA54", "another length"),
            (":0000", "too short"),
            (":00000009F7", "no such record"),
            (":0100zz00AA55", "not a record"),
            (":01000000AA55", "ends the file"),
        ] {
            let message = read(wrong, 4).unwrap_err();
            assert!(message.contains(why), "{wrong}: {message}");
        }
    }

    #[test]
    fn fuse_maps_have_a_default() {
        let read = |fields: &str| Fuses::read(&format!("\u{2}for people*{fields}\u{3}0000"), 100);
        let fuses = read("QF12*QP20*F1*L0002 00\n 1 0*N L9 is a note*C0FDB*").unwrap();
        let shown: Vec<_> = (0..13).map(|address| fuses.connects(address)).collect();
        let connected = [2, 3, 5];
        let expected = (0..13).map(|address| (address < 12).then(|| connected.contains(&address)));
        assert_eq!(shown, expected.collect::<Vec<_>>());
        assert_eq!(fuses.len(), 12);
        // 1101 0011 in the first byte, turned over, and 1111 in the second.
        assert_eq!(fuses.sum(), 0xd3 + 0x0f);
        assert!(fuses.is_doubtful);
        assert!(!read("QF12*F1*L0002 0010*C00E2*").unwrap().is_doubtful);
        // Without a default the others do not connect.
        assert_eq!(read("QF2*L1 0*").unwrap().connects(0), Some(false));
        for (wrong, why) in [
            ("L0 0*", "does not come first"),
            ("F0*", "is missing"),
            ("QF4*L3 00*", "`L3 00`"),
            ("QF4*L0 2*", "`L0 2`"),
            ("QFx*", "`QFx`"),
            ("QF101*", "at most 100"),
        ] {
            let message = read(wrong).unwrap_err();
            assert!(message.contains(why), "{wrong}: {message}");
        }
        assert!(Fuses::read("nothing", 9).unwrap_err().contains("no JEDEC"));
    }
}
