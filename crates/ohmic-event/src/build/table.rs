//! Analog models that a table describes, often one in a file.

use std::sync::Arc;

use ohmic_base::SimResult;

use super::{Builder, CodeInstance};
use crate::analog::{Block, Law};
use crate::law::grid::{Grid, Lookup};
use crate::params::Reader;
use crate::spectrum::{Arrangement, Filter};
use crate::wave::{Scaling, Wave, Waves};

impl Builder<'_> {
    /// `pwlts` and `filesource`.
    pub(super) fn waves(
        &mut self,
        instance: &CodeInstance,
        reader: &mut Reader<'_>,
    ) -> SimResult<()> {
        let outputs = &instance.ports[0];
        let waves = if instance.model.kind == "pwlts" {
            vec![Wave::read(reader)?]
        } else {
            let scaling = Scaling::read(reader, outputs.len())?;
            let (waves, has_more) =
                self.file(instance, reader, "file", "filesource.txt", |text| scaling.parse(text))?;
            if has_more {
                reader.warn("the file has more values in a line than there are outputs");
            }
            waves
        };
        let mut terminals = Vec::with_capacity(outputs.len());
        for (index, output) in outputs.iter().enumerate() {
            let name = instance.name.clone();
            let name = if outputs.len() == 1 { name } else { format!("{name}#{index}") };
            terminals.push(self.terminal(&name, output)?);
        }
        self.waves.push(Waves::new(self.layout, instance.name.clone(), waves, terminals));
        Ok(())
    }

    /// `table2d` and `table3d`. Models with the same file share its contents.
    pub(super) fn grid(
        &mut self,
        instance: &CodeInstance,
        reader: &mut Reader<'_>,
        axes: usize,
    ) -> SimResult<()> {
        let usual = format!("{axes}D-table-model.txt");
        let key = (reader.text("file", &usual)?, axes);
        let grid = if let Some(grid) = self.grids.get(&key) {
            Arc::clone(grid)
        } else {
            let grid =
                self.file(instance, reader, "file", &usual, |text| Grid::parse(text, axes))?;
            let grid = Arc::new(grid);
            self.grids.insert(key, Arc::clone(&grid));
            grid
        };
        let law = Arc::new(Lookup::read(reader, grid)?);
        self.function(instance, law, 0..axes, axes..axes + 1)
    }

    /// `xfer`.
    pub(super) fn filter(
        &mut self,
        instance: &CodeInstance,
        reader: &mut Reader<'_>,
    ) -> SimResult<()> {
        let arrangement = Arrangement::read(reader)?;
        let table = reader.list("table")?;
        let spectrum = match (reader.is_given("file"), table.is_empty()) {
            (true, true) => {
                self.file(instance, reader, "file", "", |text| arrangement.parse(text))?
            }
            (false, false) => match arrangement.table(&table) {
                Ok(spectrum) => spectrum,
                Err(reason) => return reader.error(format!("`table`: {reason}")),
            },
            _ => return reader.error("`xfer` needs either `table` or `file`"),
        };
        let input = self.input_of(instance, 0)?;
        let terminal = self.output_at(instance, 1)?;
        let law =
            Law::Sum { terms: vec![(0.0, 1.0)], out_gain: spectrum.at_rest(), out_offset: 0.0 };
        let block = Block::new(self.layout, instance.name.clone(), law, vec![input], terminal);
        self.filters.push(Filter::new(block, spectrum));
        Ok(())
    }
}
