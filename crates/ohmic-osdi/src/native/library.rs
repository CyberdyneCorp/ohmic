//! Opens a library, checks it and copies its description.

use std::collections::HashMap;
use std::ffi::{CStr, c_char};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use libloading::Library;

use super::callbacks;
use super::module::{Functions, Module, NodeInfo, NoiseInfo, Offsets, Parameter, ValueKind};
use crate::abi::{
    Descriptor, Descriptor04, LimFunction, LogFn, NOISE_TABLE, NONE, PARAMETER_INTEGER,
    PARAMETER_REAL, PARAMETER_TEXT, PARAMETER_TYPE_MASK,
};

/// More modules, nodes or parameters than this mean that the file is damaged.
const MAX_ITEMS: u32 = 1 << 20;
/// Largest data of one instance or model, in bytes.
const MAX_SIZE: u32 = 1 << 28;

/// The modules of every file opened so far. Libraries are never closed, since
/// devices hold the addresses of their functions.
static OPEN: Mutex<Option<HashMap<PathBuf, &'static [Module]>>> = Mutex::new(None);

/// Loads the library at `path`, which runs native code, and describes its modules.
pub(crate) fn open(path: &Path) -> Result<&'static [Module], String> {
    // An absolute path also keeps the system from searching other folders.
    let path = path.canonicalize().map_err(|error| error.to_string())?;
    let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
    let open = open.get_or_insert_default();
    if let Some(modules) = open.get(&path) {
        return Ok(modules);
    }
    let library = Box::leak(Box::new(load(&path)?));
    let modules = Box::leak(read(library)?.into_boxed_slice());
    open.insert(path, modules);
    Ok(modules)
}

fn load(path: &Path) -> Result<Library, String> {
    #[cfg(unix)]
    let library = {
        use libloading::os::unix;
        // Missing functions show now and not in the middle of a simulation.
        let flags = unix::RTLD_NOW | unix::RTLD_LOCAL;
        // SAFETY: this runs the initialisation code of the library. The user
        // named the file, which the guide says is running a program.
        unsafe { unix::Library::open(Some(path), flags) }.map(Library::from)
    };
    #[cfg(not(unix))]
    // SAFETY: as above.
    let library = unsafe { Library::new(path) };
    library.map_err(|error| format!("it is not a library for this system: {error}"))
}

/// The address of an exported variable.
fn symbol<T>(library: &'static Library, name: &str) -> Result<Option<*mut T>, String> {
    // SAFETY: only the address is taken, and the type is that of a pointer to
    // the variable, whatever the variable is.
    let found = unsafe { library.get::<*mut T>(name.as_bytes()) };
    match found.ok().map(|symbol| *symbol).filter(|address| !address.is_null()) {
        Some(address) if !address.is_aligned() => Err(format!("`{name}` is misplaced")),
        found => Ok(found),
    }
}

fn number(library: &'static Library, name: &str) -> Result<Option<u32>, String> {
    let address = symbol::<u32>(library, name)?;
    // SAFETY: the interface defines the variables read here as `uint32_t`.
    Ok(address.map(|address| unsafe { address.read() }))
}

fn required<T>(found: Option<T>, name: &str) -> Result<T, String> {
    found.ok_or_else(|| format!("it is not a compiled Verilog-A model: it has no `{name}`"))
}

fn read(library: &'static Library) -> Result<Vec<Module>, String> {
    let needed = |name: &str| required(number(library, name)?, name);
    let version = (needed("OSDI_VERSION_MAJOR")?, needed("OSDI_VERSION_MINOR")?);
    let (least, extended) = match version {
        (0, 3) => (size_of::<Descriptor>(), false),
        (0, 4) => (size_of::<Descriptor04>(), true),
        (major, minor) => {
            return Err(format!(
                "it uses version {major}.{minor} of OSDI, but only 0.3 and 0.4 are supported"
            ));
        }
    };
    let stride = match number(library, "OSDI_DESCRIPTOR_SIZE")? {
        Some(size) => size as usize,
        None if extended => return required(None, "OSDI_DESCRIPTOR_SIZE"),
        None => least,
    };
    if stride < least || !stride.is_multiple_of(align_of::<Descriptor>()) {
        return Err(format!("its descriptors have {stride} bytes, but {least} are expected"));
    }
    let count = limited(needed("OSDI_NUM_DESCRIPTORS")?, "modules")?;
    let first = required(symbol::<u8>(library, "OSDI_DESCRIPTORS")?, "OSDI_DESCRIPTORS")?;
    if !first.cast::<Descriptor04>().is_aligned() {
        return Err("`OSDI_DESCRIPTORS` is misplaced".to_owned());
    }
    connect(library)?;
    let describe = |index: usize| {
        // SAFETY: the array has `count` descriptors of `stride` bytes, each at
        // least as large as the type of this version, and `stride` keeps them
        // aligned. They stay in place because the library is never closed.
        let (descriptor, extension) = unsafe {
            let address = first.add(index * stride);
            let extension = extended.then(|| &*address.cast::<Descriptor04>());
            (&*address.cast::<Descriptor>(), extension)
        };
        module(descriptor, extension)
            .map_err(|error| format!("its module number {} is damaged: {error}", index + 1))
    };
    (0..count).map(describe).collect()
}

/// Gives the library the functions it calls.
fn connect(library: &'static Library) -> Result<(), String> {
    if let Some(slot) = symbol::<Option<LogFn>>(library, "osdi_log")? {
        // SAFETY: `osdi_log` is a variable for such a function. No device of
        // this library exists yet, so nothing reads it at the same time.
        unsafe { slot.write(Some(callbacks::LOG)) };
    }
    let Some(count) = number(library, "OSDI_LIM_TABLE_LEN")? else { return Ok(()) };
    let count = limited(count, "limiting functions")?;
    let table = required(symbol::<LimFunction>(library, "OSDI_LIM_TABLE")?, "OSDI_LIM_TABLE")?;
    for index in 0..count {
        // SAFETY: the table has `count` entries, and as above nothing else
        // uses it yet.
        let entry = unsafe { &mut *table.add(index) };
        let name = text(entry.name)?;
        let known = callbacks::limit_functions();
        let Some((_, _, function)) =
            known.iter().find(|(known, args, _)| *known == name && *args == entry.num_args)
        else {
            let args = entry.num_args;
            return Err(format!("it needs a `$limit` function `{name}` with {args} arguments"));
        };
        entry.func_ptr = *function;
    }
    Ok(())
}

fn limited(count: u32, what: &str) -> Result<usize, String> {
    if count > MAX_ITEMS {
        return Err(format!("it claims to have {count} {what}"));
    }
    Ok(count as usize)
}

/// A name in the library. Only addresses found in its tables may come here.
fn text(address: *const c_char) -> Result<String, String> {
    if address.is_null() {
        return Err("a name is missing".to_owned());
    }
    // SAFETY: names in descriptors are C strings that are never changed.
    Ok(unsafe { CStr::from_ptr(address) }.to_string_lossy().into_owned())
}

/// A table of the library. Only addresses found in descriptors may come here.
fn list<T: Copy>(address: *const T, count: u32, what: &str) -> Result<&'static [T], String> {
    let count = limited(count, what)?;
    if count == 0 {
        return Ok(&[]);
    }
    if address.is_null() || !address.is_aligned() {
        return Err(format!("its table of {what} is missing"));
    }
    // SAFETY: the descriptor says that the table has `count` entries. It is
    // constant, and stays in place because the library is never closed.
    Ok(unsafe { std::slice::from_raw_parts(address, count) })
}

/// Checks a descriptor and copies it.
fn module(descriptor: &Descriptor, extension: Option<&Descriptor04>) -> Result<Module, String> {
    let nodes = list(descriptor.nodes, descriptor.num_nodes, "nodes")?;
    if descriptor.num_terminals > descriptor.num_nodes {
        return Err("it has more terminals than nodes".to_owned());
    }
    let node = |index: u32| match nodes.get(index as usize) {
        Some(_) => Ok(index),
        None => Err(format!("there is no node {index}")),
    };
    let or_ground = |index: u32| if index == NONE { Ok(None) } else { node(index).map(Some) };
    let entries =
        list(descriptor.jacobian_entries, descriptor.num_jacobian_entries, "derivatives")?;
    let collapsible = list(descriptor.collapsible, descriptor.num_collapsible, "node pairs")?;
    let noise = list(descriptor.noise_sources, descriptor.num_noise_src, "noise sources")?;
    let kinds = match extension {
        Some(extension) => {
            list(extension.noise_source_type, descriptor.num_noise_src, "noise types")?
        }
        None => &[],
    };
    let described = |(index, source): (usize, &crate::abi::NoiseSource)| {
        Ok::<_, String>(NoiseInfo {
            name: text(source.name)?,
            from: node(source.nodes.first)?,
            to: or_ground(source.nodes.second)?,
            is_table: kinds.get(index) == Some(&NOISE_TABLE),
        })
    };
    let settable = limited(descriptor.num_params, "parameters")?;
    if descriptor.num_instance_params > descriptor.num_params {
        return Err("it has more instance parameters than parameters".to_owned());
    }
    Ok(Module {
        name: text(descriptor.name)?,
        nodes: nodes
            .iter()
            .map(|node| Ok(NodeInfo { name: text(node.name)?, is_flow: node.is_flow != 0 }))
            .collect::<Result<_, String>>()?,
        terminals: descriptor.num_terminals as usize,
        entries: entries
            .iter()
            .map(|entry| Ok((node(entry.nodes.first)?, node(entry.nodes.second)?)))
            .collect::<Result<_, String>>()?,
        collapsible: collapsible
            .iter()
            .map(|pair| Ok((node(pair.first)?, or_ground(pair.second)?)))
            .collect::<Result<_, String>>()?,
        noise: noise.iter().enumerate().map(described).collect::<Result<_, _>>()?,
        parameters: parameters(descriptor)?,
        settable,
        instance_parameters: descriptor.num_instance_params as usize,
        states: limited(descriptor.num_states, "states")?,
        has_step_bound: descriptor.bound_step_offset != NONE,
        functions: functions(descriptor)?,
        offsets: offsets(descriptor)?,
    })
}

fn parameters(descriptor: &Descriptor) -> Result<Vec<Parameter>, String> {
    let count = limited(descriptor.num_params, "parameters")?
        + limited(descriptor.num_opvars, "output variables")?;
    list(descriptor.param_opvar, count as u32, "parameters")?
        .iter()
        .map(|entry| {
            let aliases = limited(entry.num_alias, "names")?;
            let names = list(entry.name, aliases as u32 + 1, "names")?;
            let kind = match entry.flags & PARAMETER_TYPE_MASK {
                PARAMETER_REAL => ValueKind::Real,
                PARAMETER_INTEGER => ValueKind::Integer,
                PARAMETER_TEXT => ValueKind::Text,
                other => return Err(format!("a parameter has the unknown type {other}")),
            };
            Ok(Parameter {
                names: names.iter().map(|name| text(*name)).collect::<Result<_, _>>()?,
                kind,
                length: limited(entry.len, "values in a parameter")?,
            })
        })
        .collect()
}

fn functions(descriptor: &Descriptor) -> Result<Functions, String> {
    fn present<F>(function: Option<F>, name: &str) -> Result<F, String> {
        function.ok_or_else(|| format!("it has no function `{name}`"))
    }
    if descriptor.num_noise_src > 0 {
        present(descriptor.load_noise, "load_noise")?;
    }
    Ok(Functions {
        access: present(descriptor.access, "access")?,
        setup_model: present(descriptor.setup_model, "setup_model")?,
        setup_instance: present(descriptor.setup_instance, "setup_instance")?,
        eval: present(descriptor.eval, "eval")?,
        noise: descriptor.load_noise,
        residual_resist: present(descriptor.load_residual_resist, "load_residual_resist")?,
        residual_react: present(descriptor.load_residual_react, "load_residual_react")?,
        rhs_dc: present(descriptor.load_spice_rhs_dc, "load_spice_rhs_dc")?,
        rhs_tran: present(descriptor.load_spice_rhs_tran, "load_spice_rhs_tran")?,
        jacobian_resist: present(descriptor.load_jacobian_resist, "load_jacobian_resist")?,
        jacobian_react: present(descriptor.load_jacobian_react, "load_jacobian_react")?,
    })
}

/// Checks that everything the simulator writes lies inside the instance.
fn offsets(descriptor: &Descriptor) -> Result<Offsets, String> {
    let (instance_size, model_size) = (descriptor.instance_size, descriptor.model_size);
    if instance_size > MAX_SIZE || model_size > MAX_SIZE {
        return Err(format!("its data takes {instance_size} and {model_size} bytes"));
    }
    let inside = |offset: u32, count: u32, size: usize, what: &str| {
        let offset = offset as usize;
        if count > 0 && offset + count as usize * size > instance_size as usize {
            return Err(format!("its {what} lie outside of its data"));
        }
        Ok(offset)
    };
    let pointer = size_of::<*mut f64>();
    let entries = descriptor.num_jacobian_entries;
    let table = list(descriptor.jacobian_entries, entries, "derivatives")?;
    let react = table.iter().map(|entry| match entry.react_ptr_off {
        NONE => Ok(None),
        offset => inside(offset, 1, pointer, "pointers").map(Some),
    });
    Ok(Offsets {
        instance_size: instance_size as usize,
        model_size: model_size as usize,
        nodes: inside(descriptor.node_mapping_offset, descriptor.num_nodes, 4, "node numbers")?,
        states: inside(descriptor.state_idx_off, descriptor.num_states, 4, "state numbers")?,
        collapsed: inside(descriptor.collapsed_offset, descriptor.num_collapsible, 1, "flags")?,
        resist: inside(descriptor.jacobian_ptr_resist_offset, entries, pointer, "pointers")?,
        react: react.collect::<Result<_, _>>()?,
    })
}

#[cfg(test)]
mod tests {
    use std::ptr;

    use super::*;
    use crate::abi::{Node, NodePair};

    /// A module with one node, no derivatives and no functions.
    fn descriptor() -> Descriptor {
        static NODE: Table = Table([Node {
            name: c"p".as_ptr(),
            units: ptr::null(),
            residual_units: ptr::null(),
            resist_residual_off: NONE,
            react_residual_off: NONE,
            resist_limit_rhs_off: NONE,
            react_limit_rhs_off: NONE,
            is_flow: 0,
        }]);
        struct Table([Node; 1]);
        // SAFETY: the table never changes.
        unsafe impl Sync for Table {}
        Descriptor {
            name: c"test".as_ptr(),
            num_nodes: 1,
            num_terminals: 1,
            nodes: NODE.0.as_ptr(),
            num_jacobian_entries: 0,
            jacobian_entries: ptr::null(),
            num_collapsible: 0,
            collapsible: ptr::null(),
            collapsed_offset: 0,
            noise_sources: ptr::null(),
            num_noise_src: 0,
            num_params: 0,
            num_instance_params: 0,
            num_opvars: 0,
            param_opvar: ptr::null(),
            node_mapping_offset: 0,
            jacobian_ptr_resist_offset: 0,
            num_states: 0,
            state_idx_off: 0,
            bound_step_offset: NONE,
            instance_size: 4,
            model_size: 0,
            access: None,
            setup_model: None,
            setup_instance: None,
            eval: None,
            load_noise: None,
            load_residual_resist: None,
            load_residual_react: None,
            load_limit_rhs_resist: None,
            load_limit_rhs_react: None,
            load_spice_rhs_dc: None,
            load_spice_rhs_tran: None,
            load_jacobian_resist: None,
            load_jacobian_react: None,
            load_jacobian_tran: None,
        }
    }

    /// The reason why a changed descriptor is refused.
    fn refusal(change: impl Fn(&mut Descriptor)) -> String {
        let mut descriptor = descriptor();
        change(&mut descriptor);
        module(&descriptor, None).unwrap_err()
    }

    #[test]
    fn damaged_descriptors_are_refused() {
        static PAIR: [NodePair; 1] = [NodePair { first: 0, second: 7 }];
        assert_eq!(refusal(|_| {}), "it has no function `access`");
        assert!(refusal(|d| d.num_nodes = 0).contains("more terminals"));
        assert!(refusal(|d| d.num_nodes = u32::MAX).contains("4294967295 nodes"));
        assert!(refusal(|d| d.nodes = ptr::null()).contains("table of nodes is missing"));
        assert!(refusal(|d| d.name = ptr::null()).contains("name is missing"));
        assert!(refusal(|d| d.num_instance_params = 1).contains("more instance parameters"));
        let pair = |d: &mut Descriptor| {
            d.collapsible = PAIR.as_ptr();
            d.num_collapsible = 1;
        };
        assert_eq!(refusal(pair), "there is no node 7");
        let offsets = |change: fn(&mut Descriptor)| {
            let mut descriptor = descriptor();
            change(&mut descriptor);
            super::offsets(&descriptor).err()
        };
        assert_eq!(offsets(|_| {}), None);
        assert!(offsets(|d| d.node_mapping_offset = 1).unwrap().contains("node numbers"));
        assert!(offsets(|d| d.num_states = 2).unwrap().contains("state numbers"));
        assert!(offsets(|d| d.instance_size = u32::MAX).unwrap().contains("bytes"));
    }
}
