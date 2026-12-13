import { create } from "zustand";
import { Channel, invoke } from "@tauri-apps/api/core";
export type Artifact = {
  diagnostics: {
    observed: string[];
    unverified: string[];
    issueCount: number;
    examples: string[];
  };
  relativePath: string;
  logicalBytes: number;
  risk: "safe" | "caution" | "blocked";
  reason: string;
  restore: string;
};
export type Project = {
  revision: string;
  path: string;
  ecosystems: string[];
  workspaceMembers: string[];
  staleness: string;
  lastSourceEdit: string | null;
  artifacts: Artifact[];
};
type Report = {
  reusedArtifacts: number;
  schemaVersion: number;
  scanId: string;
  status: string;
  projects: Project[];
  safeBytes: number;
  cautionBytes: number;
  staleProjects: number;
  durationMs: number;
  filesScanned: number;
  directoriesScanned: number;
  warnings: string[];
};
type Preview = { root: string; days: number; saved: number; report: Report };
type Progress = { requestId: string; count: number; projects: Project[] };
type State = {
  requestId?: string;
  live: Project[];
  preview?: Preview;
  reportRoot?: string;
  reportDays?: number;
  changed?: number;
  date?: number;
  cancelling?: boolean;
  root: string;
  days: number;
  busy: boolean;
  count: number;
  message: string;
  report?: Report;
  chosen: Set<Artifact>;
  label: string;
  set: (patch: Partial<State>) => void;
};
export const useScan = create<State>((set) => ({
  root: localStorage.root || "",
  days: Number(localStorage.days) || 90,
  busy: false,
  count: 0,
  live: [],
  chosen: new Set(),
  message: "",
  label: "",
  set,
}));
const update = useScan.setState;
export function canAct(s: State) {
  return (
    !!s.report && !s.busy && s.reportRoot === s.root && s.days === s.reportDays
  );
}
export function returnToReport() {
  const s = useScan.getState();
  if (s.busy || !s.reportRoot || !s.reportDays) return;
  localStorage.root = s.reportRoot;
  localStorage.days = String(s.reportDays);
  update({ root: s.reportRoot, days: s.reportDays, message: "" });
}
function requireActive(scanId: string) {
  const s = useScan.getState();
  if (!canAct(s) || s.report?.scanId !== scanId)
    throw Error("Scan this folder or return to the previous report.");
  return reviewSelection(s.report, s.chosen);
}
export async function choose() {
  try {
    const root = await invoke<string | null>("select_folder");
    if (root) {
      localStorage.root = root;
      update({ root, message: "" });
    }
    return root;
  } catch (e) {
    update({ message: String(e) });
  }
}
export async function restorePreview() {
  const { root, days } = useScan.getState();
  if (!root) return;
  try {
    const preview = await invoke<Preview | null>("load_preview", {
      root,
      days,
    });
    const current = useScan.getState();
    if (
      preview &&
      current.root === root &&
      current.days === days &&
      !current.busy &&
      !current.report
    )
      update({ preview });
  } catch {
    /* Preview is optional when no native session is available. */
  }
}

const canonical = (values: string[] = []) => JSON.stringify([...values].sort());
export function changedProjects(before: Project[], after: Project[]) {
  const previous = new Map(before.map((p) => [p.path, p]));
  let changed = 0;
  for (const p of after) {
    const old = previous.get(p.path);
    if (
      !old ||
      old.revision !== p.revision ||
      canonical(old.ecosystems) !== canonical(p.ecosystems) ||
      canonical(old.workspaceMembers) !== canonical(p.workspaceMembers) ||
      old.staleness !== p.staleness ||
      old.artifacts.length !== p.artifacts.length ||
      p.artifacts.some((artifact, i) => {
        const prior = old.artifacts[i];
        return (
          artifact.relativePath !== prior.relativePath ||
          artifact.risk !== prior.risk ||
          artifact.logicalBytes !== prior.logicalBytes ||
          artifact.restore !== prior.restore ||
          artifact.reason !== prior.reason
        );
      })
    )
      changed++;
    previous.delete(p.path);
  }
  return changed + previous.size;
}

const seen = new Set<string>();
export function receiveProgress(event: Progress) {
  const s = useScan.getState();
  if (!s.busy || s.cancelling || event.requestId !== s.requestId) return;
  const additions = event.projects.filter(
    (p) => !seen.has(p.path) && seen.add(p.path),
  );
  update({
    count: Math.max(s.count, event.count),
    live: additions.length ? s.live.concat(additions) : s.live,
  });
}
export async function start(full = false) {
  const {
    root,
    days,
    busy,
    report: previous,
    reportRoot,
    preview,
  } = useScan.getState();
  if (busy || !root.trim()) return;
  seen.clear();
  const requestId = crypto.randomUUID();
  update({
    requestId,
    busy: true,
    cancelling: false,
    live: [],
    count: 0,
    message: "",
  });
  const progress = new Channel<Progress>();
  progress.onmessage = receiveProgress;
  try {
    const report = await invoke<Report>("start_scan", {
      root,
      staleDays: days,
      requestId,
      full,
      progress,
    });
    if (report.status === "cancelled") {
      update({ message: "Scan cancelled. Previous results preserved." });
    } else {
      const baseline =
        reportRoot === root
          ? previous
          : preview?.root === root && preview.days === days
            ? preview.report
            : undefined;
      update({
        report,
        reportRoot: root,
        reportDays: days,
        chosen: new Set(),
        date: Date.now(),
        preview: undefined,
        changed: baseline
          ? changedProjects(baseline.projects, report.projects)
          : undefined,
        label: root + " · " + days + " day threshold",
      });
      localStorage.root = root;
    }
  } catch (e) {
    update({ message: String(e) });
  } finally {
    seen.clear();
    update({ busy: false, cancelling: false, requestId: undefined, live: [] });
  }
}
export function stop() {
  const id = useScan.getState().requestId;
  update({ cancelling: true });
  invoke("cancel_scan", { requestId: id }).catch((e) => {
    if (useScan.getState().requestId === id)
      update({ message: String(e), cancelling: false });
  });
}
export const size = (n: number) => {
  const u = n < 1000 ? 0 : Math.min(6, Math.floor(Math.log10(n) / 3));
  return (
    (n / 1000 ** u).toFixed(u ? 2 : 0) +
    " " +
    ["B", "KB", "MB", "GB", "TB", "PB", "EB"][u]
  );
};
export const total = (a: Artifact[]) =>
  a.reduce((s, x) => s + x.logicalBytes, 0);
export const eligible = (p: Project) =>
  p.artifacts.filter((a) => a.risk !== "blocked");
export const name = (p: Project) => p.path.split(/[\\/]/).pop() || p.path;
export function toggle(items: Artifact[]) {
  if (!canAct(useScan.getState())) return;
  const chosen = new Set(useScan.getState().chosen);
  const remove = items.every((a) => chosen.has(a));
  items.forEach((a) => {
    if (a.risk !== "blocked") {
      if (remove) chosen.delete(a);
      else chosen.add(a);
    }
  });
  update({ chosen });
}

export type Outcome = { path: string; bytes: number; error: string | null };
export function movedSummary(results: Outcome[]) {
  const moved = results.filter((item) => item.error === null);
  return {
    count: moved.length,
    bytes: moved.reduce((n, item) => n + item.bytes, 0),
  };
}
export const safeItems = (p: Project) =>
  p.artifacts.filter((a) => a.risk === "safe");

export function reviewSelection(report: Report, chosen: Set<Artifact>) {
  const s = useScan.getState();
  const active = canAct(s) && s.report === report;
  const indices: number[] = [];
  let index = 0;
  const projects = report.projects
    .map((p) => ({
      path: p.path,
      artifacts: p.artifacts.filter((a) => {
        const id = index++;
        if (!active || !chosen.has(a) || a.risk === "blocked") return false;
        indices.push(id);
        return true;
      }),
    }))
    .filter((p) => p.artifacts.length);
  const items = projects.flatMap((p) => p.artifacts);
  const plan = {
    schemaVersion: report.schemaVersion,
    scanId: report.scanId,
    status: report.status,
    warnings: report.warnings,
    logicalBytes: total(items),
    projects,
  };
  return { indices, items, plan };
}
export async function exportPlan(
  plan: ReturnType<typeof reviewSelection>["plan"],
) {
  const current = requireActive(plan.scanId);
  if (
    !current.indices.length ||
    JSON.stringify(current.plan) !== JSON.stringify(plan)
  )
    throw Error("Selection changed. Review it again.");
  return invoke<boolean>("export_plan", {
    plan: JSON.stringify(plan, null, 2),
  });
}
export async function cleanSelection(scanId: string, indices: number[]) {
  const current = requireActive(scanId);
  if (
    !indices.length ||
    JSON.stringify(current.indices) !== JSON.stringify(indices)
  )
    throw Error("Selection changed. Review it again.");
  return invoke<Outcome[] | null>("clean", { scanId, indices });
}
