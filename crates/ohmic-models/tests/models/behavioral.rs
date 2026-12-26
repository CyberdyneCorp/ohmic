//! Behavioural sources, driven by a test double of an expression.

use std::sync::Arc;

use ohmic_base::Unknown;
use ohmic_device::{
    BoundExpression, CircuitLayout, ElementKind, ElementSpec, ExpressionInputs, Options, ParamSet,
    ParamValue,
};

use crate::circuit::{Circuit, Moment, STATIC};

/// `x0 * x1 * ... + 10 time + temperature`.
#[derive(Debug)]
struct Product(Vec<Unknown>);

impl BoundExpression for Product {
    fn unknowns(&self) -> &[Unknown] {
        &self.0
    }

    fn eval(&self, inputs: &ExpressionInputs<'_>, derivatives: &mut [f64]) -> f64 {
        let values = inputs.values;
        for (at, derivative) in derivatives.iter_mut().enumerate() {
            let others = values.iter().enumerate().filter(|(other, _)| *other != at);
            *derivative = others.map(|(_, value)| value).product();
        }
        values.iter().product::<f64>() + 10.0 * inputs.time + inputs.temperature
    }
}

type Kind = fn(Arc<dyn BoundExpression>) -> ElementKind;

/// One source between `a` and ground that reads `count` other nodes.
fn source(kind: Kind, count: usize, params: &[(&str, f64)], celsius: f64) -> Circuit {
    let mut layout = CircuitLayout::new();
    let a = layout.node("a");
    let read = (0..count).map(|at| layout.node(&format!("n{at}"))).collect();
    let expression: Arc<dyn BoundExpression> = Arc::new(Product(read));
    let kind = kind(expression);
    let mut set = ParamSet::default();
    for (name, value) in params {
        set.set(*name, ParamValue::Number(*value));
    }
    let terminals = vec![a, Unknown::GROUND];
    let spec = ElementSpec { name: "b1".into(), kind, terminals, model: None, params: set };
    let options = Options { temperature: celsius + 273.15, ..Options::default() };
    Circuit::from_elements(&[spec], layout, options).unwrap()
}

#[test]
fn a_current_and_its_derivatives() {
    let circuit = source(
        ElementKind::BehavioralCurrent,
        2,
        &[("m", 2.0), ("tc1", 0.01), ("tc2", 1e-4)],
        37.0,
    );
    let factor = 2.0 * (1.0 + 0.1 + 0.01);
    let x = [0.0, 0.0, 3.0, 5.0];
    let moment = Moment { time: 0.5, transient: true, ..STATIC };
    let loads = circuit.load(&x, &[], moment);
    assert!((loads.f[1] - factor * (15.0 + 5.0 + 37.0)).abs() < 1e-12);
    assert!((loads.g[1][2] - factor * 5.0).abs() < 1e-12);
    assert!((loads.g[1][3] - factor * 3.0).abs() < 1e-12);
}

#[test]
fn a_charge_and_its_derivatives() {
    let circuit = source(ElementKind::BehavioralCharge, 2, &[("m", 2.0), ("tc1", 0.01)], 37.0);
    let loads = circuit.load(&[0.0, 0.0, 3.0, 5.0], &[], STATIC);
    assert!((loads.q[1] - 2.2 * (15.0 + 37.0)).abs() < 1e-12);
    assert!((loads.c[1][2] - 2.2 * 5.0).abs() < 1e-12);
    assert!((loads.c[1][3] - 2.2 * 3.0).abs() < 1e-12);
    assert_eq!((loads.f[1], loads.g[1][2]), (0.0, 0.0));
}

#[test]
fn a_voltage_with_more_inputs_than_fit_on_the_stack() {
    let circuit = source(ElementKind::BehavioralVoltage, 10, &[], 27.0);
    let mut x = vec![2.0; circuit.size()];
    x[0] = 0.0;
    let branch = circuit.index("b1");
    x[branch] = 0.25;
    let loads = circuit.load(&x, &[], STATIC);
    // v(a) - (2^10 + 27)
    assert!((loads.f[branch] - (2.0 - 1051.0)).abs() < 1e-9);
    assert!((loads.g[branch][circuit.index("n7")] + 512.0).abs() < 1e-9);
    assert!((loads.g[branch][1] - 1.0).abs() < 1e-15 && (loads.f[1] - 0.25).abs() < 1e-15);
}

#[test]
fn sources_do_not_ramp_behavioural_expressions() {
    let circuit = source(ElementKind::BehavioralCurrent, 1, &[], 0.0);
    let half = Moment { source_scale: 0.5, ..STATIC };
    assert_eq!(circuit.load(&[0.0, 0.0, 4.0], &[], half).f[1], 4.0);
}
