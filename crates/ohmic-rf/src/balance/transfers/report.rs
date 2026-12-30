//! The tables of `.pac` and `.pxf`.

use num_complex::Complex64;
use ohmic_base::SimResult;
use ohmic_device::{Circuit, ConversionRequest, TransferRequest, UnknownKind};
use ohmic_engine::toolkit::unknown_table;
use ohmic_results::{
    PERIODIC_AC, PERIODIC_TRANSFER, Quantity, Run, TableInfo, Variable, outer_sweep_name,
};

use super::Transfers;

/// Whether a source is a voltage source, which has a current among the unknowns.
pub(super) fn is_voltage(circuit: &Circuit, source: &str) -> bool {
    let mut unknowns = circuit.topology.unknowns.iter();
    unknowns.any(|info| info.kind == UnknownKind::Current && info.name == source)
}

pub(super) fn responses(
    circuit: &Circuit,
    request: &ConversionRequest,
    found: &Transfers,
    run: &mut Run<'_>,
) -> SimResult<()> {
    let columns = 1..circuit.topology.shown().len();
    let table = |name, leading| unknown_table(circuit, name, true, leading);
    write(PERIODIC_AC, table, columns, (found, request.product), run)?;
    summary(circuit, PERIODIC_AC[2], request, found, run)
}

pub(super) fn transfers(
    circuit: &Circuit,
    request: &TransferRequest,
    found: &Transfers,
    run: &mut Run<'_>,
) -> SimResult<()> {
    let table = |analysis, leading: Vec<Variable>| {
        let name = |source: &String| format!("tf_{source}");
        let gains = request.sources.iter().map(name);
        let gains = gains.map(|name| Variable { name, quantity: Quantity::Other });
        let variables = leading.into_iter().chain(gains).collect();
        TableInfo { analysis, title: circuit.title.clone(), complex: true, variables }
    };
    let columns = 0..request.sources.len();
    let conversion = &request.conversion;
    write(PERIODIC_TRANSFER, table, columns, (found, conversion.input), run)?;
    summary(circuit, PERIODIC_TRANSFER[2], conversion, found, run)
}

/// Writes the table for the product `wanted`, then that of all products, one after the other.
fn write(
    names: [&'static str; 3],
    table: impl Fn(&'static str, Vec<Variable>) -> TableInfo,
    columns: std::ops::Range<usize>,
    (found, wanted): (&Transfers, [i32; 2]),
    run: &mut Run<'_>,
) -> SimResult<()> {
    let scale = || Variable { name: "frequency".to_owned(), quantity: Quantity::Frequency };
    let outer = Variable { name: outer_sweep_name("frequency"), quantity: Quantity::Frequency };
    let pairs = |values: &[Complex64]| -> Vec<f64> {
        values.iter().flat_map(|value| [value.re, value.im]).collect()
    };
    run.sink.begin(&table(names[0], vec![scale()]))?;
    if let Some(product) = found.place(wanted) {
        for (offset, rows) in found.offsets.iter().zip(&found.values) {
            run.cancel.check()?;
            let mut row = vec![*offset, 0.0];
            row.extend(pairs(&rows[product][columns.clone()]));
            run.sink.row(&row)?;
        }
    }
    run.sink.end()?;
    run.sink.begin(&table(names[1], vec![scale(), outer]))?;
    for (product, frequency) in found.frequencies.iter().enumerate() {
        run.cancel.check()?;
        for (offset, rows) in found.offsets.iter().zip(&found.values) {
            let mut row = vec![*offset, 0.0, *frequency, 0.0];
            row.extend(pairs(&rows[product][columns.clone()]));
            run.sink.row(&row)?;
        }
    }
    run.sink.end()
}

/// Writes the frequencies of the tones and the estimated error.
fn summary(
    circuit: &Circuit,
    analysis: &'static str,
    request: &ConversionRequest,
    found: &Transfers,
    run: &mut Run<'_>,
) -> SimResult<()> {
    let mut values = vec![];
    for (name, tone) in ["frequency", "frequency2"].into_iter().zip(&request.steady.tones) {
        values.push((name, Quantity::Frequency, tone.frequency));
    }
    values.push(("error", Quantity::Other, found.error));
    run.sink.begin(&TableInfo {
        analysis,
        title: circuit.title.clone(),
        complex: false,
        variables: values
            .iter()
            .map(|&(name, quantity, _)| Variable { name: name.to_owned(), quantity })
            .collect(),
    })?;
    run.sink.row(&values.iter().map(|value| value.2).collect::<Vec<_>>())?;
    run.sink.end()
}
