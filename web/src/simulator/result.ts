/** Puts the events of a simulation together to a `SimulationResult`. */

import type {
  AnalysisResult,
  Diagnostic,
  EventVariable,
  PointResult,
  SimulationEvent,
  SimulationResult,
  SimulationStatus,
  TerminalCurrents,
  Waveform,
  WaveformSet,
} from "../contracts";

const FIRST_CAPACITY = 256;

/** Numbers that arrive piece by piece. */
class GrowingColumn {
  #values = new Float64Array(FIRST_CAPACITY);
  #length = 0;

  append(piece: Float64Array): void {
    const length = this.#length + piece.length;
    if (length > this.#values.length) {
      // Older views keep the old memory, so nobody sees values change.
      const larger = new Float64Array(Math.max(length, this.#values.length * 2));
      larger.set(this.#values.subarray(0, this.#length));
      this.#values = larger;
    }
    this.#values.set(piece, this.#length);
    this.#length = length;
  }

  view(): Float64Array {
    return this.#values.subarray(0, this.#length);
  }

  /** Gives memory back that is not needed. */
  finish(): void {
    this.#values = this.#values.slice(0, this.#length);
  }
}

interface Column {
  variable: EventVariable;
  real: GrowingColumn;
  /** Created with the first imaginary part. */
  imaginary: GrowingColumn | null;
  /** Created when the node opens for the first time. */
  openings: GrowingColumn | null;
}

class Table {
  readonly #event: Extract<SimulationEvent, { type: "table" }>;
  readonly #columns: Column[];
  #length = 0;
  #complete = false;

  constructor(event: Extract<SimulationEvent, { type: "table" }>) {
    this.#event = event;
    this.#columns = event.variables.map((variable) => ({
      variable,
      real: new GrowingColumn(),
      imaginary: null,
      openings: null,
    }));
  }

  append({ count, columns }: Extract<SimulationEvent, { type: "rows" }>): void {
    columns.forEach(({ real, imaginary }, index) => {
      const column = this.#columns[index];
      if (!column) return;
      column.real.append(real);
      if (imaginary) (column.imaginary ??= new GrowingColumn()).append(imaginary);
    });
    this.#length += count;
  }

  open({ nodes }: Extract<SimulationEvent, { type: "openings" }>): void {
    for (const { column: index, times } of nodes) {
      const column = this.#columns[index];
      if (column) (column.openings ??= new GrowingColumn()).append(Float64Array.from(times));
    }
  }

  end(complete: boolean): void {
    this.#complete = complete;
    for (const { real, imaginary, openings } of this.#columns) {
      real.finish();
      imaginary?.finish();
      openings?.finish();
    }
  }

  snapshot(): WaveformSet {
    const { table: id, point, analysis, name, hasScale, outerSweeps, buses } = this.#event;
    const waves = this.#columns.map(({ variable, real, imaginary, openings }): Waveform => {
      const values = { real: real.view(), imaginary: imaginary?.view() ?? null };
      return { ...variable, ...values, ...(openings && { openings: openings.view() }) };
    });
    const first = hasScale ? 1 : 0;
    return {
      id,
      point,
      analysis,
      name,
      scale: hasScale ? (waves[0] ?? null) : null,
      outer: waves.slice(first, first + outerSweeps),
      waves: waves.slice(first + outerSweeps),
      ...(buses.length > 0 && { buses }),
      length: this.#length,
      complete: this.#complete,
    };
  }
}

export class ResultBuilder {
  readonly #run: number;
  readonly #tables: Table[] = [];
  /** Finished tables do not change, so their snapshots are kept. */
  readonly #finished = new Map<Table, WaveformSet>();
  #currents: TerminalCurrents[] = [];
  #points: PointResult[] = [];
  #pointCount = 1;
  #status: SimulationStatus = "running";
  #message: string | null = null;
  #title = "";
  #diagnostics: Diagnostic[] = [];
  #analyses: SimulationResult["analyses"] = [];
  #notes: string[] = [];
  #progress: SimulationResult["progress"] = {
    fraction: 0,
    point: 0,
    analysis: 0,
    fallback: null,
  };

  constructor(run: number) {
    this.#run = run;
  }

  add(event: SimulationEvent): void {
    switch (event.type) {
      case "loaded":
        this.#title = event.title;
        this.#notes = event.notes;
        this.#analyses = event.analyses;
        this.#pointCount = event.points;
        this.#report(event.diagnostics);
        if (!event.runnable) this.#status = "invalid";
        break;
      case "point": {
        const { index, label, error } = event;
        const values = event.values.map(([name, value]) => ({ name, value }));
        this.#points = [...this.#points, { index, label, values, error, analyses: [] }];
        this.#report(event.diagnostics);
        break;
      }
      case "progress":
        this.#advance(event.point, event.analysis, event.fraction, event.fallback);
        break;
      case "table":
        this.#tables[event.table] = new Table(event);
        break;
      case "rows":
        this.#tables[event.table]?.append(event);
        break;
      case "openings":
        this.#tables[event.table]?.open(event);
        break;
      case "currents": {
        const { type: _type, ...currents } = event;
        this.#currents = [...this.#currents, currents];
        break;
      }
      case "table-end": {
        const table = this.#tables[event.table];
        table?.end(event.complete);
        if (table) this.#finished.set(table, table.snapshot());
        break;
      }
      case "analysis-end": {
        const { measurements, fourier, texts, error } = event;
        this.#endAnalysis(event.point, { measurements, fourier, texts, error });
        this.#report(event.diagnostics);
        this.#advance(event.point, event.analysis, 1, null);
        break;
      }
      case "finished":
        this.#report(event.diagnostics);
        break;
    }
  }

  /** Ends the simulation. Without a status, the events tell which one it is. */
  finish(status?: SimulationStatus, message: string | null = null): SimulationResult {
    if (this.#status === "running") this.#status = status ?? this.#outcome();
    this.#message = message;
    return this.snapshot();
  }

  snapshot(): SimulationResult {
    return {
      run: this.#run,
      status: this.#status,
      message: this.#message,
      title: this.#title,
      diagnostics: this.#diagnostics,
      notes: this.#notes,
      analyses: this.#analyses,
      progress: this.#progress,
      points: this.#points,
      sets: this.#tables.map((table) => this.#finished.get(table) ?? table.snapshot()),
      currents: this.#currents,
    };
  }

  #outcome(): SimulationStatus {
    const failed = ({ error, analyses }: PointResult) =>
      error !== null || analyses.some((analysis) => analysis.error !== null);
    return this.#points.some(failed) ? "failed" : "done";
  }

  /** Every point of a sweep finds the same again, so repeats are left out. */
  #report(diagnostics: Diagnostic[]): void {
    const known = new Set(this.#diagnostics.map((diagnostic) => JSON.stringify(diagnostic)));
    const fresh = diagnostics.filter((diagnostic) => !known.has(JSON.stringify(diagnostic)));
    if (fresh.length > 0) this.#diagnostics = [...this.#diagnostics, ...fresh];
  }

  #endAnalysis(point: number, result: AnalysisResult): void {
    this.#points = this.#points.map((known) =>
      known.index === point ? { ...known, analyses: [...known.analyses, result] } : known,
    );
  }

  #advance(point: number, analysis: number, part: number, fallback: string | null): void {
    const each = this.#analyses.length || 1;
    const fraction = (point * each + analysis + part) / (this.#pointCount * each);
    this.#progress = { fraction: Math.min(fraction, 1), point, analysis, fallback };
  }
}
