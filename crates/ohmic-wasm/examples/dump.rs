//! Prints the transient analysis of a netlist as a value change dump with the analog signals:
//! `cargo run -p ohmic-wasm --example dump -- examples/sar_converter.cir`.
//! The tests of the WebAssembly file compare the file that the page writes with this.

use ohmic_base::CancelToken;
use ohmic_results::{VcdOptions, write_vcd};
use ohmic_session::{BatchSettings, Session};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("expected the path of a netlist")?;
    let text = std::fs::read_to_string(&path)?;
    let (session, _) = Session::parse(path.into(), text, &[]);
    let session = session.ok_or("the netlist has errors")?;
    let cancel = CancelToken::default();
    let points = session.run_all(&BatchSettings::new(&cancel))?;
    let mut tables = points.iter().flat_map(|point| &point.analyses).flat_map(|run| &run.tables);
    let table = tables.find(|table| table.info.analysis == "tran").ok_or("there is no .tran")?;
    let options = VcdOptions::choose(&table.info, &session.deck().buses, &[], &["all".to_owned()])?;
    Ok(write_vcd(table, &options, &mut std::io::stdout().lock())?)
}
