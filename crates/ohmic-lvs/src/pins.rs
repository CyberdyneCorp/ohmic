//! Which pins of a device can be exchanged.

use crate::circuit::Class;
use crate::compare::pin_name;

type Group = Vec<usize>;

/// Finds the groups of pins that the kind of a class and the rules let change places. `drawn` are
/// the names of its pins in the order of the layout, if both sides have names.
pub(crate) fn groups(class: &mut Class, drawn: Option<&[String]>) -> Result<(), String> {
    let pair = class.traits.kind.pair();
    if class.traits.swap && pair.is_none() {
        return Err(format!(
            "`swap=yes` has no effect on `{}`, whose kind is `{}`; name the pins with `.permute`",
            class.name,
            format!("{:?}", class.traits.kind).to_lowercase()
        ));
    }
    let mut found: Vec<Group> = Vec::new();
    for pins in &class.traits.permuted {
        let mut group = Group::new();
        for pin in pins {
            let at = place(class, drawn, pin)?;
            if group.contains(&at) || found.iter().any(|other| other.contains(&at)) {
                return Err(format!(
                    "the pin `{pin}` of `{}` is twice in `.permute`; pins that can all be \
                     exchanged belong in one statement",
                    class.name
                ));
            }
            group.push(at);
        }
        found.push(group);
    }
    if let Some(ends) = pair {
        join_ends(class, ends, &mut found)?;
    }
    found.iter_mut().for_each(|group| group.sort_unstable());
    class.groups = found;
    Ok(())
}

/// Adds the two ends of a transistor or a resistor, unless a rule has a group with both.
fn join_ends(class: &mut Class, ends: [usize; 2], found: &mut Vec<Group>) -> Result<(), String> {
    let count = |group: &Group| ends.iter().filter(|end| group.contains(end)).count();
    if let Some(group) = found.iter().find(|group| count(group) == 2) {
        class.traits.swap = true;
        // In series is only what has two ends that differ from all other pins.
        class.traits.series &= group.len() == 2;
    } else if found.iter().any(|group| count(group) == 1) {
        if class.traits.swap {
            return Err(format!(
                "`.permute` has one end of `{}`, and both can be exchanged already; name both, \
                 or add `.device {} swap=no`",
                class.name, class.name
            ));
        }
        class.traits.series = false;
    } else if class.traits.swap {
        found.push(ends.to_vec());
    }
    Ok(())
}

/// The pin that a rule means by a name or a number, which begins at 1.
fn place(class: &Class, drawn: Option<&[String]>, pin: &str) -> Result<usize, String> {
    let own = |name: &str| {
        let ports = class.ports.as_ref()?;
        let is_like = |port: &String| pin_name(port) == pin_name(name);
        // With several pins like this one, only the name as it is written is clear.
        let like = || {
            ports
                .iter()
                .position(is_like)
                .filter(|_| ports.iter().filter(|p| is_like(p)).count() == 1)
        };
        ports.iter().position(|port| port == name).or_else(like)
    };
    let by_name = own(pin).or_else(|| class.traits.kind.pins().iter().position(|&n| n == pin));
    let number = pin.parse::<usize>().ok().and_then(|number| number.checked_sub(1));
    let number = number.filter(|&at| at < class.pins);
    let in_layout = match (number, drawn) {
        (Some(at), Some(drawn)) => drawn.get(at).and_then(|name| own(name)),
        _ => number,
    };
    let is_clear = by_name.is_none() || number.is_none() || by_name == number;
    if number != in_layout && by_name.is_none() || !is_clear {
        return Err(format!(
            "`.permute` has the pin `{pin}` of `{}`, which could be two pins: one by its number \
             and another by its name or in the other netlist",
            class.name
        ));
    }
    by_name.or(number).filter(|&at| at < class.pins).ok_or_else(|| {
        let names: Vec<String> = (0..class.pins).map(|pin| class.pin(pin)).collect();
        format!(
            "`.permute` has the pin `{pin}`, but the pins of `{}` are {}",
            class.name,
            names.join(", ")
        )
    })
}
