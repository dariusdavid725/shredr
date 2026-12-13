import test from "node:test";
import assert from "node:assert/strict";
import { mockIPC } from "@tauri-apps/api/mocks";
globalThis.window = globalThis;
globalThis.localStorage = {};
const {
  choose,
  returnToReport,
  canAct,
  safeItems,
  receiveProgress,
  changedProjects,
  restorePreview,
  reviewSelection,
  exportPlan,
  cleanSelection,
  useScan,
  toggle,
  start,
  movedSummary,
} = await import("../src/scan.ts");
const a = { risk: "safe", logicalBytes: 20 },
  b = {
    risk: "caution",
    logicalBytes: 4,
    diagnostics: {
      observed: ["Lockfile"],
      unverified: ["Local changes"],
      issueCount: 1,
      examples: [".vite-temp"],
    },
  },
  blocked = { risk: "blocked", logicalBytes: 12 };
const visible = { path: "visible", artifacts: [blocked, a] },
  hidden = { path: "hidden", artifacts: [b] };
const report = {
  schemaVersion: 2,
  scanId: "id",
  status: "partial",
  projects: [visible, hidden],
  warnings: ["skip"],
};
test.beforeEach(() =>
  useScan.setState({
    root: "A",
    reportRoot: "A",
    days: 90,
    reportDays: 90,
    report,
    chosen: new Set(),
    busy: false,
    preview: undefined,
  }),
);
test("edited root, browse, cancellation, failure, return and replacement", async () => {
  const chosen = new Set([a]);
  useScan.setState({ chosen });
  const { plan } = reviewSelection(report, chosen);
  useScan.setState({ root: "B" });
  toggle([a]);
  assert.deepEqual([...useScan.getState().chosen], [a]);
  assert.deepEqual(reviewSelection(report, chosen).indices, []);
  let commands = [];
  mockIPC((cmd) => {
    commands.push(cmd);
    return null;
  });
  await assert.rejects(exportPlan(plan));
  await assert.rejects(cleanSelection("id", [1]));
  assert.deepEqual(commands, []);
  returnToReport();
  assert.equal(canAct(useScan.getState()), true);
  mockIPC((cmd) => (cmd === "select_folder" ? "B" : { status: "cancelled" }));
  await choose();
  await start();
  assert.equal(canAct(useScan.getState()), false);
  mockIPC(() => {
    throw Error("Invalid root");
  });
  await start();
  assert.equal(canAct(useScan.getState()), false);
  returnToReport();
  assert.equal(useScan.getState().chosen, chosen);
  useScan.setState({ days: 30 });
  assert.equal(canAct(useScan.getState()), false);
  returnToReport();
  assert.equal(useScan.getState().days, 90);
  useScan.setState({ root: "B" });
  mockIPC(() => ({ ...report, scanId: "new", projects: [] }));
  await start();
  assert.equal(canAct(useScan.getState()), true);
  assert.equal(useScan.getState().chosen.size, 0);
  await assert.rejects(cleanSelection("id", [1]));
});
test("changing filters preserves previously selected caution items, bulk selection only adds safe items", () => {
  useScan.setState({ chosen: new Set([b]) });
  toggle(safeItems(visible));
  assert.deepEqual(safeItems(hidden), []);
  assert.deepEqual(
    reviewSelection(report, useScan.getState().chosen).indices,
    [1, 2],
  );
  toggle(safeItems(visible));
  assert.deepEqual([...useScan.getState().chosen], [b]);
});
test("export includes hidden selections, excludes blocked entries and keeps warnings", async () => {
  useScan.setState({ chosen: new Set([a, b]) });
  const { plan } = reviewSelection(report, new Set([a, b, blocked]));
  mockIPC((cmd, args) => {
    assert.equal(cmd, "export_plan");
    assert.deepEqual(JSON.parse(args.plan), {
      schemaVersion: 2,
      scanId: "id",
      status: "partial",
      warnings: ["skip"],
      logicalBytes: 24,
      projects: [{ path: "visible", artifacts: [a] }, hidden],
    });
    return true;
  });
  assert.equal(await exportPlan(plan), true);
});
test("cancelled scan and cleanup preserve the last report and selection", async () => {
  const chosen = new Set([b]);
  useScan.setState({ report, chosen, root: "folder", reportRoot: "folder" });
  mockIPC((cmd) => (cmd === "start_scan" ? { status: "cancelled" } : null));
  await start();
  assert.match(useScan.getState().message, /cancelled/);
  assert.equal(await cleanSelection("id", [2]), null);
  assert.equal(useScan.getState().report, report);
  assert.equal(useScan.getState().chosen, chosen);
});
test("partial failures do not count towards moved bytes", () => {
  assert.deepEqual(
    movedSummary([
      { error: null, bytes: 15 },
      { error: "busy", bytes: 90 },
    ]),
    { count: 1, bytes: 15 },
  );
});
test("preview events only affect the active scan and cannot select artifacts", () => {
  useScan.setState({
    busy: true,
    requestId: "current",
    count: 0,
    live: [],
    chosen: new Set(),
  });
  receiveProgress({ requestId: "old", count: 900, projects: [hidden] });
  receiveProgress({ requestId: "current", count: 10, projects: [visible] });
  toggle([a]);
  assert.deepEqual(useScan.getState().live, [visible]);
  assert.equal(useScan.getState().count, 10);
  assert.equal(useScan.getState().chosen.size, 0);
  useScan.setState({ busy: false });
  receiveProgress({ requestId: "current", count: 99, projects: [hidden] });
  assert.equal(useScan.getState().count, 10);
});
test("a late saved preview cannot replace a different root", async () => {
  useScan.setState({
    root: "first",
    days: 90,
    report: undefined,
    preview: undefined,
  });
  mockIPC(() => {
    useScan.setState({ root: "second" });
    return { root: "first", days: 90, report };
  });
  await restorePreview();
  assert.equal(useScan.getState().preview, undefined);
});
test("changes count added, removed and deeply modified projects once", () => {
  assert.equal(
    changedProjects(
      [visible, hidden],
      [
        { ...visible, revision: "edited" },
        { ...hidden, path: "new" },
      ],
    ),
    3,
  );
  assert.equal(changedProjects([visible, hidden], [hidden, visible]), 0);
});
test("preview comparison ignores JSON key order", () => {
  const reordered = {
    ...visible,
    artifacts: visible.artifacts.map((a) =>
      Object.fromEntries(Object.entries(a).reverse()),
    ),
  };
  assert.equal(changedProjects([visible], [reordered]), 0);
});
test("ecosystems, workspace and age change once per project, order does not matter", () => {
  const git = { ...visible, ecosystems: ["git"], workspaceMembers: ["a", "b"] };
  const unity = { ...git, ecosystems: ["git", "unity"] };
  assert.equal(changedProjects([git], [unity]), 1);
  assert.equal(
    changedProjects([git], [{ ...git, workspaceMembers: ["a"] }]),
    1,
  );
  assert.equal(
    changedProjects(
      [unity],
      [
        {
          ...unity,
          ecosystems: ["unity", "git"],
          workspaceMembers: ["b", "a"],
        },
      ],
    ),
    0,
  );
  assert.equal(
    changedProjects(
      [git],
      [{ ...unity, staleness: "stale", workspaceMembers: [] }],
    ),
    1,
  );
});
test("lost, duplicate and delayed events cannot replace two sorted final reports", async () => {
  const projects = Array.from({ length: 300 }, (_, i) => ({
    ...visible,
    path: String(i).padStart(3, "0"),
  }));
  let previous;
  mockIPC((cmd, { requestId }) => {
    if (previous)
      receiveProgress({ requestId: previous, count: 999, projects: [hidden] });
    receiveProgress({
      requestId,
      count: 200,
      projects: [projects[299], projects[299]],
    });
    assert.equal(useScan.getState().live.length, 1);
    previous = requestId;
    return { ...report, projects, scanId: requestId };
  });
  for (let i = 0; i < 2; i++) {
    await start();
    assert.deepEqual(useScan.getState().report.projects, projects);
    assert.equal(useScan.getState().live.length, 0);
  }
});
