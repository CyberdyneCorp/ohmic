//! What the project and its workbook say about the simulation.

use std::collections::HashMap;

use ohmic_base::Dialect;
use serde_json::Value;

#[derive(Default)]
pub(crate) struct Project {
    pub(crate) variables: HashMap<String, String>,
    /// The program whose models the simulation takes. `None` leaves it to `.spiceinit`.
    pub(crate) dialect: Option<Dialect>,
    /// The file with the analyses.
    pub(crate) workbook: Option<String>,
}

impl Project {
    /// Reads the `.kicad_pro` file.
    pub(crate) fn read(text: &str) -> Result<Self, String> {
        let root: Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
        let simulation = &root["schematic"]["ngspice"];
        let variables = root["text_variables"].as_object().into_iter().flatten();
        let variables = variables
            .filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_owned())))
            .collect();
        let dialect = match simulation["model_mode"].as_u64() {
            Some(1) => Some(Dialect::Ngspice),
            // The models of PSpice decide where KiCad mixes both programs.
            Some(2 | 4) => Some(Dialect::Pspice),
            Some(3) => Some(Dialect::Ltspice),
            Some(5) => Some(Dialect::NgspiceHs),
            _ => None,
        };
        let workbook = simulation["workbook_filename"].as_str().filter(|name| !name.is_empty());
        Ok(Self { variables, dialect, workbook: workbook.map(str::to_owned) })
    }
}

/// The statements of the tabs of a workbook. The first command of each is its analysis; what
/// follows says what KiCad keeps for its window.
pub(crate) fn analyses(text: &str) -> Result<Vec<String>, String> {
    let root: Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
    let mut lines: Vec<String> = Vec::new();
    for tab in root["tabs"].as_array().into_iter().flatten() {
        let command = tab["commands"][0].as_str().unwrap_or_default();
        for line in command.lines().map(str::trim).filter(|line| line.starts_with(['.', '+'])) {
            if !lines.iter().any(|known| known == line) {
                lines.push(line.to_owned());
            }
        }
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_and_workbooks() {
        let project = Project::read(
            r#"{"schematic":{"ngspice":{"model_mode":4,"workbook_filename":"a.wbk"}},
                "text_variables":{"R":"1k","n":5}}"#,
        )
        .unwrap();
        assert_eq!(project.dialect, Some(Dialect::Pspice));
        assert_eq!(project.workbook.as_deref(), Some("a.wbk"));
        assert_eq!(project.variables, HashMap::from([("R".to_owned(), "1k".to_owned())]));
        assert!(Project::read("{}").unwrap().dialect.is_none());
        assert!(Project::read("{").is_err());
        let tabs = r#"{"tabs":[{"commands":[".tran 1u 1m\n.option reltol=1e-4",".save all"]},
            {"commands":[".ac dec 10 1 1k"]},{"commands":[".tran 1u 1m"]},{}]}"#;
        let expected = [".tran 1u 1m", ".option reltol=1e-4", ".ac dec 10 1 1k"];
        assert_eq!(analyses(tabs).unwrap(), expected);
        assert!(analyses("[1").is_err());
        assert!(analyses("[]").unwrap().is_empty());
    }
}
