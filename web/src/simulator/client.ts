/** The simulator, as the page uses it. */

import type {
  CheckReport,
  SimulationRequest,
  SimulationResult,
  SimulationStatus,
  Simulator,
} from "../contracts";
import type { FromWorker, WasmRequest } from "./messages";
import { ResultBuilder } from "./result";
import { type StartWorker, WorkerSlot } from "./slot";

/** Milliseconds between two updates of a running simulation. */
const UPDATE_INTERVAL = 60;
/** Milliseconds after which a check is given up. */
const CHECK_TIMEOUT = 10_000;

interface Run {
  id: number;
  builder: ResultBuilder;
  onUpdate: ((result: SimulationResult) => void) | undefined;
  resolve: (result: SimulationResult) => void;
  timer: ReturnType<typeof setTimeout> | null;
}

interface Check {
  id: number;
  request: WasmRequest;
  resolve: (report: CheckReport | null) => void;
  timer: ReturnType<typeof setTimeout> | null;
}

function startWorker(): Worker {
  return new Worker(new URL("./worker.ts", import.meta.url), { type: "module" });
}

function wasmRequest(request: SimulationRequest): WasmRequest {
  const { netlist, parameters = {}, analyses = [], limits = {}, currents = false } = request;
  return { netlist: netlist.text, files: netlist.files, parameters, analyses, limits, currents };
}

/** The report of a check that ended without an answer. */
function failedReport(message: string): CheckReport {
  const diagnostic = { severity: "error", code: "E1190", message, hint: null, place: null } as const;
  return {
    title: "",
    diagnostics: [diagnostic],
    notes: [],
    runnable: false,
    analyses: [],
    points: 0,
    signals: [],
    requested: [],
  };
}

/**
 * Has one worker for simulations and one for checks, so that text can be
 * checked while a simulation runs. Stopping a simulation ends its worker,
 * because nothing else can interrupt it.
 */
export class SimulatorClient implements Simulator {
  readonly #runner: WorkerSlot;
  readonly #checker: WorkerSlot;
  #lastId = 0;
  #run: Run | null = null;
  #check: Check | null = null;
  #waiting: Check | null = null;

  constructor(start: StartWorker = startWorker) {
    this.#runner = new WorkerSlot(start, (message) => this.#receiveRun(message));
    this.#checker = new WorkerSlot(start, (message) => this.#receiveCheck(message));
  }

  check(request: SimulationRequest): Promise<CheckReport | null> {
    return new Promise((resolve) => {
      this.#waiting?.resolve(null);
      this.#waiting = { id: ++this.#lastId, request: wasmRequest(request), resolve, timer: null };
      if (!this.#check) this.#nextCheck();
    });
  }

  run(
    request: SimulationRequest,
    onUpdate?: (result: SimulationResult) => void,
    onBegin?: () => void,
  ): Promise<SimulationResult> {
    this.stop();
    return new Promise((resolve) => {
      const id = ++this.#lastId;
      this.#run = { id, builder: new ResultBuilder(id), onUpdate, resolve, timer: null };
      this.#runner.send({ type: "simulate", id, request: wasmRequest(request) }, onBegin);
    });
  }

  stop(): void {
    if (!this.#run) return;
    this.#runner.end();
    this.#finishRun("stopped");
  }

  dispose(): void {
    this.stop();
    this.#runner.close();
    this.#checker.close();
    this.#waiting?.resolve(null);
    this.#waiting = null;
    this.#finishCheck(null);
  }

  #receiveRun(message: FromWorker): void {
    const run = this.#run;
    if (!run) return;
    if (message.type === "crashed") {
      this.#finishRun("crashed", message.message);
    } else if (message.type === "unloaded") {
      this.#finishRun("unloaded", message.message);
    } else if (message.type === "ready") {
      return;
    } else if (message.id !== run.id) {
      return;
    } else if (message.type === "done") {
      this.#finishRun();
    } else if (message.type === "event") {
      run.builder.add(message.event);
      run.timer ??= setTimeout(() => {
        run.timer = null;
        run.onUpdate?.(run.builder.snapshot());
      }, UPDATE_INTERVAL);
    }
  }

  #finishRun(status?: SimulationStatus, message?: string): void {
    const run = this.#run;
    if (!run) return;
    this.#run = null;
    if (run.timer) clearTimeout(run.timer);
    const result = run.builder.finish(status, message ?? null);
    run.onUpdate?.(result);
    run.resolve(result);
  }

  #nextCheck(): void {
    const check = this.#waiting;
    this.#waiting = null;
    if (!check) return;
    this.#check = check;
    const watch = () => {
      check.timer = setTimeout(() => {
        this.#checker.end();
        this.#finishCheck(failedReport("checking the netlist takes too long"));
      }, CHECK_TIMEOUT);
    };
    this.#checker.send({ type: "check", id: check.id, request: check.request }, watch);
  }

  #receiveCheck(message: FromWorker): void {
    if (message.type === "crashed") {
      this.#finishCheck(failedReport(`the check failed: ${message.message}`));
    } else if (message.type === "unloaded") {
      this.#finishCheck(failedReport("the simulator could not be downloaded, so nothing was checked"));
    } else if (message.type === "report" && message.id === this.#check?.id) {
      this.#finishCheck(message.report);
    }
  }

  #finishCheck(report: CheckReport | null): void {
    const check = this.#check;
    this.#check = null;
    if (check?.timer) clearTimeout(check.timer);
    check?.resolve(report);
    this.#nextCheck();
  }
}
