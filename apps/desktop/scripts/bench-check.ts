/**
 * Library scale regression check (issue #23).
 *
 * Runs the webview benchmark (`bench-library.ts --json`) and the Rust backend
 * benchmark (`library_bench::measure_library_scale`, an ignored cargo test)
 * against the same deterministic fixtures, then compares median and worst
 * case per metric and size with `scripts/bench-budgets.json`. Exits 1 when a
 * budget is exceeded. Headless: needs no display, GPU or Tauri window.
 *
 *   pnpm bench:check                               # 1k, 5k, 20k; Rust test profile
 *   pnpm bench:check -- --sizes 1000,5000          # what CI runs
 *   pnpm bench:check -- --release                  # Rust release profile (the product budget)
 *   pnpm bench:check -- --skip-rust --json-out /tmp/bench.json
 *
 * See docs/performance-library-scale.md for the budgets and their headroom.
 */
import { execFileSync, spawnSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import type { MachineInfo } from "./bench/scale";

type Stats = { median: number; p95: number; max: number };
/** `max` is the worst-case budget; it is compared with the metric's `worst` statistic. */
type Budget = { median: number; max: number };
type WorstStatistic = "max" | "p95";
type Unit = "ms" | "MiB";
type MetricDefinition = {
  id: string;
  label: string;
  unit: Unit;
  source: "node" | "rust";
  /**
   * Statistic compared with the `max` budget. Defaults to "max" (the single
   * slowest sample). "p95" is for many-sample metrics where one GC window
   * should not decide the result (see docs/performance-library-scale.md).
   */
  worst?: WorstStatistic;
  /** Keyed by profile ("node", "test" or "release"), then by library size. */
  budgets: Record<string, Record<string, Budget>>;
};
type BudgetFile = { metrics: MetricDefinition[] };
type Observation = { metric: string; size: number; median: number; p95: number; max: number };

type NodeReport = {
  machine: MachineInfo;
  results: Array<{ size: number; scenario: string } & Stats>;
  covers: Array<{ scenario: string } & Stats>;
  startup: Array<{ size: number; parseAndModel: Stats; firstViewport: Stats; payloadBytes: number }>;
  scroll: Array<{ size: number; frame: Stats }>;
  memory: Array<{ size: number; heapDeltaBytes: number; rssBytes: number }>;
};
type RustSize = {
  size: number;
  openDb: Stats;
  itemsQuery: Stats;
  facetsQuery: Stats;
  libraryLoad: Stats;
  itemsPayloadBytes: number;
  facetsPayloadBytes: number;
  coverRequest: Stats;
  coverViewport: Stats;
  rssAfterLoadBytes: number | null;
};
type RustReport = { profile: string; iterations: number; results: RustSize[] };

type Args = {
  sizes: number[];
  iterations: number;
  release: boolean;
  skipRust: boolean;
  jsonOut: string | null;
  budgets: string;
};

const scriptDir = path.dirname(fileURLToPath(import.meta.url));
const desktopDir = path.resolve(scriptDir, "..");

function parseArgs(argv: string[]): Args {
  const args: Args = {
    sizes: [1_000, 5_000, 20_000],
    iterations: 20,
    release: false,
    skipRust: false,
    jsonOut: null,
    budgets: path.join(scriptDir, "bench-budgets.json"),
  };
  for (let index = 0; index < argv.length; index += 1) {
    const flag = argv[index];
    if (flag === "--") continue;
    if (flag === "--release") args.release = true;
    else if (flag === "--skip-rust") args.skipRust = true;
    else if (flag === "--sizes") {
      const sizes = (argv[++index] ?? "").split(",").map(Number);
      if (!sizes.length || sizes.some((size) => !Number.isInteger(size) || size <= 0)) {
        throw new Error("--sizes expects a comma-separated list of positive integers, e.g. 1000,5000");
      }
      args.sizes = sizes;
    } else if (flag === "--iterations") {
      const iterations = Number(argv[++index]);
      if (!Number.isInteger(iterations) || iterations < 5) {
        throw new Error("--iterations expects an integer of at least 5");
      }
      args.iterations = iterations;
    } else if (flag === "--json-out") {
      const target = argv[++index];
      if (!target) throw new Error("--json-out expects a file path");
      args.jsonOut = path.resolve(target);
    } else if (flag === "--budgets") {
      const target = argv[++index];
      if (!target) throw new Error("--budgets expects a file path");
      args.budgets = path.resolve(target);
    } else {
      throw new Error(`Unknown option ${flag}. Use --sizes, --iterations, --release, --skip-rust, --json-out or --budgets.`);
    }
  }
  return args;
}

function runNode(args: Args): NodeReport {
  const result = spawnSync(
    process.execPath,
    [
      "--expose-gc",
      "--import",
      "tsx",
      path.join(scriptDir, "bench-library.ts"),
      "--json",
      "--sizes",
      args.sizes.join(","),
      "--iterations",
      String(args.iterations),
    ],
    {
      cwd: desktopDir,
      encoding: "utf8",
      maxBuffer: 64 * 1024 * 1024,
      env: { ...process.env, TSX_TSCONFIG_PATH: path.join(desktopDir, "tsconfig.app.json") },
      stdio: ["ignore", "pipe", "inherit"],
    },
  );
  if (result.status !== 0) throw new Error(`bench-library.ts failed with exit code ${result.status}`);
  return JSON.parse(result.stdout) as NodeReport;
}

function runRust(args: Args): RustReport {
  const cargoArgs = [
    "test",
    "--quiet",
    "--manifest-path",
    path.join(desktopDir, "src-tauri", "Cargo.toml"),
    ...(args.release ? ["--release"] : []),
    "--lib",
    "library_bench::measure_library_scale",
    "--",
    "--ignored",
    "--exact",
    "--nocapture",
  ];
  console.error(`$ cargo ${cargoArgs.join(" ")}`);
  const result = spawnSync("cargo", cargoArgs, {
    cwd: desktopDir,
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
    env: {
      ...process.env,
      FOLIO_BENCH_SIZES: args.sizes.join(","),
      FOLIO_BENCH_ITERATIONS: String(args.iterations),
    },
    stdio: ["ignore", "pipe", "inherit"],
  });
  if (result.status !== 0) throw new Error(`cargo bench test failed with exit code ${result.status}`);
  const line = result.stdout.split("\n").find((entry) => entry.startsWith("FOLIO_BENCH_RESULT "));
  if (!line) throw new Error("cargo bench test printed no FOLIO_BENCH_RESULT line");
  return JSON.parse(line.slice("FOLIO_BENCH_RESULT ".length)) as RustReport;
}

const KEYSTROKE_SCENARIOS = [
  "search 'shadow' (title/author/series/category)",
  "search 1 char 'e' (worst-case match)",
  "search exact ISBN",
  "format EPUB + needs metadata",
  "2 tags (AND) + author",
  "search 'river' + EPUB + sort title",
  "prune 200 selected vs. results",
];
const SORT_SCENARIOS = ["sort title A–Z (all books)", "sort author A–Z (all books)", "sort year (newest)"];
const MiB = 1024 * 1024;

/** The worst scenario of a group: highest median and highest max. */
function worstOf(report: NodeReport, size: number, names: string[]): Stats {
  const rows = report.results.filter((row) => row.size === size && names.includes(row.scenario));
  if (!rows.length) throw new Error(`no ${names[0]} results for ${size}`);
  return {
    median: Math.max(...rows.map((row) => row.median)),
    p95: Math.max(...rows.map((row) => row.p95)),
    max: Math.max(...rows.map((row) => row.max)),
  };
}

function observations(node: NodeReport, rust: RustReport | null, sizes: number[]): Observation[] {
  const list: Observation[] = [];
  const push = (metric: string, size: number, value: Stats) =>
    list.push({ metric, size, median: value.median, p95: value.p95, max: value.max });
  const single = (value: number): Stats => ({ median: value, p95: value, max: value });

  for (const size of sizes) {
    const startup = node.startup.find((entry) => entry.size === size);
    const scroll = node.scroll.find((entry) => entry.size === size);
    const memory = node.memory.find((entry) => entry.size === size);
    const coverScroll = node.covers.find((entry) => entry.scenario.startsWith(`scroll ${size} covers`));
    if (!startup || !scroll || !memory || !coverScroll) throw new Error(`incomplete webview results for ${size}`);
    push("webview.startup.parseAndModel", size, startup.parseAndModel);
    push("webview.startup.firstViewport", size, startup.firstViewport);
    push("webview.filter.keystroke", size, worstOf(node, size, KEYSTROKE_SCENARIOS));
    push("webview.sort.full", size, worstOf(node, size, SORT_SCENARIOS));
    push("webview.scroll.frame", size, scroll.frame);
    push("webview.covers.viewportUpdate", size, coverScroll);
    push("webview.memory.heapRetained", size, single(memory.heapDeltaBytes / MiB));

    const backend = rust?.results.find((entry) => entry.size === size);
    if (!backend) continue;
    push("backend.startup.libraryLoad", size, backend.libraryLoad);
    push("backend.query.items", size, backend.itemsQuery);
    push("backend.query.facets", size, backend.facetsQuery);
    push("backend.covers.request", size, backend.coverRequest);
    push("backend.covers.viewport", size, backend.coverViewport);
    push("backend.payload", size, single((backend.itemsPayloadBytes + backend.facetsPayloadBytes) / MiB));
    if (backend.rssAfterLoadBytes !== null) push("backend.memory.rss", size, single(backend.rssAfterLoadBytes / MiB));
    push("startup.headlessTotal", size, {
      median: backend.libraryLoad.median + startup.parseAndModel.median + startup.firstViewport.median,
      p95: backend.libraryLoad.p95 + startup.parseAndModel.p95 + startup.firstViewport.p95,
      max: backend.libraryLoad.max + startup.parseAndModel.max + startup.firstViewport.max,
    });
  }
  return list;
}

function rustcVersion(): string {
  try {
    return execFileSync("rustc", ["--version"], { encoding: "utf8" }).trim();
  } catch {
    return "rustc not found";
  }
}

function main() {
  const args = parseArgs(process.argv.slice(2));
  const budgetFile = JSON.parse(readFileSync(args.budgets, "utf8")) as BudgetFile;
  const node = runNode(args);
  const rust = args.skipRust ? null : runRust(args);
  const rustProfile = args.release ? "release" : "test";
  const observed = observations(node, rust, args.sizes);
  const machine = { ...node.machine, rustc: rustcVersion(), rustProfile: rust ? rust.profile : "skipped" };

  type Row = Observation & {
    label: string;
    unit: Unit;
    worstStatistic: WorstStatistic;
    worst: number;
    budget: Budget | null;
    status: "ok" | "OVER" | "no budget";
  };
  const rows: Row[] = observed.map((entry) => {
    const definition = budgetFile.metrics.find((metric) => metric.id === entry.metric);
    if (!definition) throw new Error(`metric ${entry.metric} has no definition in ${args.budgets}`);
    const profile = definition.source === "node" ? "node" : rustProfile;
    const budget = definition.budgets[profile]?.[String(entry.size)] ?? null;
    const worstStatistic = definition.worst ?? "max";
    const worst = worstStatistic === "p95" ? entry.p95 : entry.max;
    const over = budget !== null && (entry.median > budget.median || worst > budget.max);
    return {
      ...entry,
      label: definition.label,
      unit: definition.unit,
      worstStatistic,
      worst,
      budget,
      status: budget === null ? "no budget" : over ? "OVER" : "ok",
    };
  });

  console.log(
    `\nLibrary scale check · ${args.iterations} iterations · sizes ${args.sizes.join(", ")} · Rust profile ${machine.rustProfile}`,
  );
  console.log(
    `Machine: ${machine.cpu}, ${machine.cores} cores, ${machine.memoryGiB} GiB, ${machine.os} (${machine.arch}), Node ${machine.node}, ${machine.rustc}, load ${machine.loadAverage.join(" ")}\n`,
  );
  const width = Math.max(...rows.map((row) => row.label.length));
  const num = (value: number) => value.toFixed(2).padStart(8);
  console.log(
    `${"metric".padEnd(width)} |   size | ${"median".padStart(8)} | ${"p95".padStart(8)} | ${"max".padStart(8)} | budget median / worst       | status`,
  );
  console.log(`${"-".repeat(width)}-|--------|----------|----------|----------|-----------------------------|-------`);
  for (const row of rows) {
    const budget = row.budget
      ? `${num(row.budget.median)} / ${num(row.budget.max)} ${row.worstStatistic.padEnd(3)}`
      : "".padEnd(23);
    console.log(
      `${row.label.padEnd(width)} | ${String(row.size).padStart(6)} | ${num(row.median)} | ${num(row.p95)} | ${num(row.max)} | ${budget} ${row.unit.padEnd(3)}| ${row.status}`,
    );
  }
  console.log("Worst case is the max, or the p95 where the budget column says p95.");

  if (args.jsonOut) {
    writeFileSync(args.jsonOut, JSON.stringify({ machine, iterations: args.iterations, rows, node, rust }, null, 2));
    console.log(`\nWrote ${args.jsonOut}`);
  }

  const over = rows.filter((row) => row.status === "OVER");
  if (over.length) {
    console.error(`\n${over.length} budget(s) exceeded:`);
    for (const row of over) {
      console.error(
        `  ${row.label} at ${row.size}: median ${row.median.toFixed(2)} (budget ${row.budget?.median}), ${row.worstStatistic} ${row.worst.toFixed(2)} (budget ${row.budget?.max}) ${row.unit}`,
      );
    }
    console.error("See docs/performance-library-scale.md before raising a budget.");
    process.exitCode = 1;
  } else {
    console.log("\nAll budgets met.");
  }
}

try {
  main();
} catch (error: unknown) {
  console.error(error instanceof Error ? error.message : error);
  process.exitCode = 2;
}
