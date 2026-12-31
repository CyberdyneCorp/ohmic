//! The functions that JavaScript calls.
#![allow(unreachable_pub, reason = "what JavaScript calls must be `pub`, and Rust cannot see it")]

use std::cell::RefCell;

use js_sys::{Array, Float32Array, Float64Array, Function, Object, Reflect};
use ohmic_base::{SimError, SimResult};
use serde::Serialize;
use serde_wasm_bindgen::Serializer;
use wasm_bindgen::prelude::*;

use crate::{Column, Drawing, Event, Host, Limits, Request};

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = performance, js_name = now)]
    fn performance_now() -> f64;

    #[wasm_bindgen(js_namespace = console, js_name = error)]
    fn console_error(message: &str);
}

thread_local! {
    /// Receives the events of the running simulation. It is not in [`Page`],
    /// because analyses want sinks that could move to another thread.
    static LISTENER: RefCell<Option<Function>> = const { RefCell::new(None) };
}

/// Writes a panic to the console, since WebAssembly only says `unreachable`.
#[wasm_bindgen(start)]
fn start() {
    std::panic::set_hook(Box::new(|info| console_error(&info.to_string())));
}

/// The version of the simulator.
#[must_use]
#[wasm_bindgen]
pub fn version() -> String {
    env!("CARGO_PKG_VERSION").to_owned()
}

/// Reads a request. `serde_wasm_bindgen` looks only for the members that it knows, so the others
/// are found first.
fn request_from(value: JsValue) -> Result<Request, JsError> {
    check_members("request", &value, Request::MEMBERS)?;
    let limits = Reflect::get(&value, &"limits".into()).unwrap_or_default();
    check_members("limits", &limits, Limits::MEMBERS)?;
    Ok(serde_wasm_bindgen::from_value(value)?)
}

/// Refuses an object with members of other names.
fn check_members(what: &str, value: &JsValue, known: &[&str]) -> Result<(), JsError> {
    let Some(object) = value.dyn_ref::<Object>() else { return Ok(()) };
    let names = Object::keys(object);
    for name in names.iter().filter_map(|name| name.as_string()) {
        if !known.contains(&name.as_str()) {
            let known = known.join("`, `");
            return Err(JsError::new(&format!("`{what}` has no member `{name}`, only `{known}`")));
        }
    }
    Ok(())
}

/// Compiles a netlist. Takes a request and returns a report.
#[wasm_bindgen]
pub fn check(request: JsValue) -> Result<JsValue, JsError> {
    let request = request_from(request)?;
    Ok(plain(&crate::check(&request))?)
}

/// Takes a netlist apart for a drawing. Takes a request and returns an outline.
#[wasm_bindgen]
pub fn outline(request: JsValue) -> Result<JsValue, JsError> {
    let request = request_from(request)?;
    Ok(plain(&crate::outline(&request))?)
}

/// Makes the netlist of a schematic of `KiCad`. Takes `{ files }` and returns a conversion.
#[wasm_bindgen(js_name = convertSchematic)]
pub fn convert_schematic(drawing: JsValue) -> Result<JsValue, JsError> {
    check_members("drawing", &drawing, &["files"])?;
    let drawing: Drawing = serde_wasm_bindgen::from_value(drawing)?;
    Ok(plain(&crate::convert(&drawing))?)
}

/// Runs a netlist and calls `listener` with every event.
#[wasm_bindgen]
pub fn simulate(request: JsValue, listener: Function) -> Result<(), JsError> {
    let request = request_from(request)?;
    LISTENER.set(Some(listener));
    let result = crate::simulate(&request, &Page);
    LISTENER.set(None);
    Ok(result?)
}

/// The page that called.
struct Page;

impl Host for Page {
    fn now(&self) -> f64 {
        performance_now()
    }

    fn emit(&self, event: Event) -> SimResult<()> {
        let refuse = |why: String| SimError::Request(format!("the page took no event: {why}"));
        let value = match event {
            Event::Rows { table, count, columns } => rows(table, count, &columns),
            Event::Currents { table, terminals, times, values } => {
                let terminals = plain(&terminals).map_err(|error| refuse(error.to_string()))?;
                currents(table, terminals, &times, &values)
            }
            event => plain(&event).map_err(|error| refuse(error.to_string()))?,
        };
        let listener = LISTENER.with_borrow(Clone::clone);
        let listener = listener.ok_or_else(|| refuse("nobody listens".to_owned()))?;
        let answer = listener.call1(&JsValue::NULL, &value);
        answer.map(|_| ()).map_err(|error| refuse(format!("{error:?}")))
    }
}

/// Plain objects, with `null` for what is absent.
fn plain(value: &impl Serialize) -> Result<JsValue, serde_wasm_bindgen::Error> {
    value.serialize(&Serializer::new().serialize_missing_as_null(true))
}

/// Rows with every column as a `Float64Array` that JavaScript owns.
fn rows(table: usize, count: usize, columns: &[Column]) -> JsValue {
    let array = |values: &[f64]| JsValue::from(Float64Array::from(values));
    let column = |column: &Column| {
        let imaginary = column.imaginary.as_deref().map_or(JsValue::NULL, array);
        object([("real", array(&column.real)), ("imaginary", imaginary)])
    };
    object([
        ("type", "rows".into()),
        ("table", (table as f64).into()),
        ("count", (count as f64).into()),
        ("columns", columns.iter().map(column).collect::<Array>().into()),
    ])
}

/// The currents into terminals, as arrays that JavaScript owns.
fn currents(table: usize, terminals: JsValue, times: &[f64], values: &[f32]) -> JsValue {
    object([
        ("type", "currents".into()),
        ("table", (table as f64).into()),
        ("terminals", terminals),
        ("times", Float64Array::from(times).into()),
        ("values", Float32Array::from(values).into()),
    ])
}

fn object<const N: usize>(fields: [(&str, JsValue); N]) -> JsValue {
    let object = Object::new();
    for (name, value) in fields {
        // Setting a field of a new, plain object cannot fail.
        let _always = Reflect::set(&object, &name.into(), &value);
    }
    object.into()
}
