import { createRoot } from "react-dom/client";

import { useEffect, useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  Radar,
  FolderOpen,
  ScanLine,
  ShieldCheck,
  HardDrive,
  Clock3,
  Layers3,
  Search,
  ChevronRight,
  Settings2,
  X,
  ArrowUpDown,
  Square,
  FolderGit2,
  Check,
  Copy,
  FileCode2,
  Boxes,
  Braces,
  Terminal,
  LockKeyhole,
} from "lucide-react";
import {
  type Outcome,
  safeItems,
  reviewSelection,
  cleanSelection,
  movedSummary,
  exportPlan,
  canAct,
  returnToReport,
  restorePreview,
  choose,
  start,
  stop,
  useScan,
  name,
  total,
  size,
  eligible,
  toggle,
  type Artifact,
  type Project,
} from "./scan";
import "./style.css";

function Evidence({ artifact }: { artifact: Artifact }) {
  const d = artifact.diagnostics;
  return (
    <div className="evidence">
      {d.issueCount > 0 && (
        <div>
          <small>
            PATH FINDINGS · {d.issueCount} · SHOWING {d.examples.length}
          </small>
          <ul>
            {d.examples.map((path, i) => (
              <li key={i}>
                <code>{path}</code>
              </li>
            ))}
          </ul>
        </div>
      )}
      <small>OBSERVED</small>
      <ul>
        {d.observed.map((fact, i) => (
          <li key={i}>{fact}</li>
        ))}
      </ul>
      <small>UNVERIFIED</small>
      <ul>
        {d.unverified.map((gap, i) => (
          <li key={i}>{gap}</li>
        ))}
      </ul>
    </div>
  );
}
function Pick({ items, label }: { items: Artifact[]; label: string }) {
  const chosen = useScan((s) => s.chosen);
  const locked = useScan((s) => !canAct(s));
  const count = items.filter((a) => chosen.has(a)).length;
  return (
    <input
      type="checkbox"
      aria-label={label}
      ref={(el) => {
        if (el) el.indeterminate = count > 0 && count < items.length;
      }}
      disabled={locked || !items.length}
      checked={count > 0 && count === items.length}
      onChange={() => toggle(items)}
    />
  );
}
function Detail({ p, close }: { p: Project; close: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [copy, setCopy] = useState("");
  useEffect(() => {
    dialog.current?.showModal();
  }, []);
  return (
    <dialog
      ref={dialog}
      onClose={close}
      onClick={(e) => {
        if (e.target === dialog.current) dialog.current.close();
      }}
    >
      <article>
        <div className="flex items-center justify-between">
          <small>PROJECT DETAILS</small>
          <button aria-label="Close" onClick={close}>
            <X />
          </button>
        </div>
        <h2>{name(p)}</h2>
        <p>{p.path}</p>
        <p>
          {p.ecosystems.join(" · ")} · {p.staleness}
        </p>
        <p>
          Last source edit ·{" "}
          {p.lastSourceEdit
            ? new Date(p.lastSourceEdit).toLocaleString()
            : "Unknown"}
        </p>
        {p.workspaceMembers.length > 0 && (
          <section>
            <small>WORKSPACE MEMBERS</small>
            {p.workspaceMembers.map((m) => (
              <p key={m}>{m}</p>
            ))}
          </section>
        )}
        <section>
          <small>ARTIFACTS · {p.artifacts.length}</small>
        </section>
        {!p.artifacts.length && <p>No artifacts detected.</p>}
        {p.artifacts.map((a) => (
          <section className="card" key={a.relativePath}>
            <div className="flex gap-3 items-center">
              <Pick
                items={a.risk === "blocked" ? [] : [a]}
                label={a.relativePath}
              />
              <b className="grow">{a.relativePath}</b>
              {size(a.logicalBytes)}
            </div>
            <p>
              <strong className={a.risk}>{a.risk}</strong> · {a.reason}
            </p>
            <Evidence artifact={a} />
            <small>RESTORE INSTRUCTIONS</small>
            <button
              className="command"
              title="Copy"
              onClick={async () => {
                try {
                  await navigator.clipboard.writeText(a.restore);
                  setCopy(a.relativePath);
                } catch {
                  setCopy("failed");
                }
              }}
            >
              {a.restore}
              {copy === a.relativePath ? <Check /> : <Copy />}
            </button>
            {copy === "failed" && <p>Clipboard unavailable</p>}
          </section>
        ))}
      </article>
    </dialog>
  );
}

const columns = ["Project", "Ecosystem", "Last source edit", "Eligible size"];
function Results({ projects }: { projects: Project[] }) {
  const [query, Q] = useState(""),
    [stack, S] = useState(""),
    [age, A] = useState(""),
    [risk, R] = useState("");
  const [sort, order] = useState({ key: 3, dir: -1 });
  const [detail, D] = useState<Project>();
  const area = useRef<HTMLDivElement>(null);
  const stacks = useMemo(
    () => [...new Set(projects.flatMap((p) => p.ecosystems))].sort(),
    [projects],
  );
  const categories = ["active", "recent", "stale", "dormant", "unknown"];
  const counts = useMemo(() => {
    const n: Record<string, number> = {};
    for (const p of projects) n[p.staleness] = (n[p.staleness] || 0) + 1;
    return n;
  }, [projects]);
  const rows = useMemo(
    () =>
      projects
        .filter(
          (p) =>
            (!stack || p.ecosystems.includes(stack)) &&
            (!age || p.staleness === age) &&
            (!risk || p.artifacts.some((a) => a.risk === risk)) &&
            p.path.toLowerCase().includes(query.toLowerCase()),
        )
        .map((p) => ({
          p,
          values: [
            name(p),
            p.ecosystems[0],
            p.lastSourceEdit ? Date.parse(p.lastSourceEdit) : 0,
            total(eligible(p)),
          ],
        }))
        .sort((a, b) => {
          const x = a.values[sort.key],
            y = b.values[sort.key];
          return (
            sort.dir *
            (typeof x === "number" ? x - Number(y) : x.localeCompare(String(y)))
          );
        }),
    [query, stack, age, risk, projects, sort],
  );
  const v = useVirtualizer({
    count: rows.length,
    getScrollElement: () => area.current,
    estimateSize: () => 68,
    overscan: 6,
  });
  useEffect(() => {
    if (area.current) area.current.scrollTop = 0;
  }, [query, stack, age, risk, sort]);
  const safe = useMemo(() => rows.flatMap(({ p }) => safeItems(p)), [rows]);
  return (
    <section className="tablebox">
      <nav className="radar" aria-label="Project Radar">
        <small>
          <Radar /> PROJECT RADAR
        </small>
        {["", ...categories].map((c) => (
          <button
            key={c}
            aria-pressed={age === c}
            onClick={() => A(c === age ? "" : c)}
          >
            {c ? c[0].toUpperCase() + c.slice(1) : "All"}{" "}
            <b>{c ? counts[c] || 0 : projects.length}</b>
          </button>
        ))}
      </nav>
      <div className="filters">
        <h3>
          Projects <span>{rows.length}</span>
        </h3>
        <label className="search">
          <Search />
          <input
            placeholder="Search projects"
            value={query}
            onChange={(e) => Q(e.target.value)}
          />
        </label>
        <select
          aria-label="Ecosystem"
          value={stack}
          onChange={(e) => S(e.target.value)}
        >
          <option value="">All ecosystems</option>
          {stacks.map((x) => (
            <option key={x}>{x}</option>
          ))}
        </select>
        <select
          aria-label="Risk"
          value={risk}
          onChange={(e) => R(e.target.value)}
        >
          <option value="">All risks</option>
          {["safe", "caution", "blocked"].map((x) => (
            <option key={x}>{x}</option>
          ))}
        </select>
      </div>
      <div className="line head">
        <Pick label="Select safe artifacts in matching projects" items={safe} />
        {columns.map((x, key) => (
          <button
            key={x}
            onClick={() =>
              order({ key, dir: key === sort.key ? -sort.dir : 1 })
            }
          >
            {x}
            {key === sort.key ? sort.dir > 0 ? " ↑" : " ↓" : <ArrowUpDown />}
          </button>
        ))}
      </div>
      <div className="overflow-auto grow" ref={area}>
        {!rows.length && (
          <p className="text-center p-8">
            {projects.length
              ? "No projects match these filters."
              : "No project markers found in this folder."}
          </p>
        )}
        <div style={{ height: v.getTotalSize(), position: "relative" }}>
          {v.getVirtualItems().map((i) => {
            const { p, values } = rows[i.index];
            return (
              <div
                key={i.key}
                className="line row"
                style={{ transform: "translateY(" + i.start + "px)" }}
              >
                <Pick
                  label={"Select " + name(p) + " including caution"}
                  items={eligible(p)}
                />
                <button className="contents" onClick={() => D(p)}>
                  <span className="flex items-center gap-3 min-w-0">
                    <FolderGit2 className="text-teal-300" />
                    <span className="truncate text-left">
                      {name(p)}
                      <em title={p.path}>{p.path}</em>
                    </span>
                  </span>
                  <span>
                    <b className="tag">{p.ecosystems[0]}</b>
                    {p.ecosystems.length > 1 &&
                      " +" + (p.ecosystems.length - 1)}
                  </span>
                  <span>
                    {p.lastSourceEdit
                      ? new Date(p.lastSourceEdit).toLocaleDateString()
                      : "—"}
                    <em>{p.staleness}</em>
                  </span>
                  <span>
                    {size(Number(values[3]))}
                    <em>
                      {[...new Set(p.artifacts.map((a) => a.risk))].map((r) => (
                        <strong key={r} className={r}>
                          {r}{" "}
                        </strong>
                      ))}
                    </em>
                  </span>
                  <ChevronRight />
                </button>
              </div>
            );
          })}
        </div>
      </div>
      {detail && <Detail p={detail} close={() => D(undefined)} />}
    </section>
  );
}

function Review({ close }: { close: () => void }) {
  const { report, chosen } = useScan();
  const dialog = useRef<HTMLDialogElement>(null);
  const [saving, setSaving] = useState(false);
  const [cleaning, setCleaning] = useState(false);
  const [results, setResults] = useState<Outcome[]>();
  const [message, setMessage] = useState("");
  useEffect(() => {
    dialog.current?.showModal();
  }, []);
  useEffect(() => {
    if (results)
      useScan.setState({
        report: undefined,
        chosen: new Set(),
        label: "",
        message: "",
      });
  }, [results]);
  if (results) {
    const moved = movedSummary(results);
    return (
      <dialog ref={dialog} onClose={close} aria-label="Cleanup report">
        <article>
          <h2>Cleanup report</h2>
          <p>
            {moved.count} of {results.length} moved · {size(moved.bytes)}
          </p>
          <p>
            Restore folders from the Windows Recycle Bin. Space stays occupied
            until the bin is emptied.
          </p>
          <section className="flex gap-3">
            <button onClick={close}>Close</button>
            <button
              className="primary"
              onClick={() => {
                close();
                start();
              }}
            >
              Scan again
            </button>
          </section>
          {results.map((item) => (
            <section className="card" key={item.path}>
              <b>{item.path}</b>
              <p className={item.error ? "caution" : "safe"}>
                {item.error || "Moved to Recycle Bin"} · {size(item.bytes)}
              </p>
            </section>
          ))}
        </article>
      </dialog>
    );
  }
  if (!report) return null;
  const { indices, items, plan } = reviewSelection(report, chosen);
  const { projects } = plan;
  const caution = items.filter((a) => a.risk === "caution");
  async function clean() {
    setCleaning(true);
    setSaving(true);
    setMessage(
      "Confirm in Windows. Selected folders will be checked again before moving.",
    );
    try {
      const outcomes = await cleanSelection(plan.scanId, indices);
      if (outcomes === null) {
        setMessage("Cleanup cancelled.");
        return;
      }
      setResults(outcomes);
    } catch (e) {
      setMessage(String(e) + " Close and scan again.");
    } finally {
      setSaving(false);
      setCleaning(false);
    }
  }
  async function save() {
    setSaving(true);
    setMessage("");
    try {
      if (await exportPlan(plan)) setMessage("Plan saved.");
    } catch (e) {
      setMessage(String(e));
    } finally {
      setSaving(false);
    }
  }
  return (
    <dialog
      ref={dialog}
      onClose={close}
      onCancel={(e) => {
        if (saving) e.preventDefault();
      }}
      aria-label="Review selection"
    >
      <article>
        <div className="flex items-center justify-between">
          <h2>Review selection</h2>
          <button aria-label="Close" disabled={saving} onClick={close}>
            <X />
          </button>
        </div>
        <p>
          {items.length} selected across {projects.length} projects ·{" "}
          {size(plan.logicalBytes)}
        </p>
        <p>
          Logical sizes are estimates. Hard links may keep data on disk after
          the bin is emptied.
        </p>
        <p>
          Includes selections hidden by filters. Review local edits and stop
          running builds before cleanup.
        </p>
        {report.warnings.length > 0 && (
          <p className="caution">Scan warnings · {report.warnings.length}</p>
        )}
        {caution.length > 0 && (
          <section>
            <p className="caution">
              Caution · {caution.length} items · {size(total(caution))}
            </p>
            <button
              disabled={saving}
              onClick={() => {
                toggle(caution);
                setMessage("");
              }}
            >
              Exclude caution items
            </button>
          </section>
        )}
        <section>
          <button
            className="primary"
            disabled={saving || !items.length}
            onClick={save}
          >
            Export JSON
          </button>
          <button
            className="mt-3"
            disabled={saving || !items.length}
            onClick={clean}
          >
            {cleaning ? "Checking selection…" : "Move to Recycle Bin…"}
          </button>
          <p role="status">{message}</p>
        </section>
        {projects.map((p) => (
          <section key={p.path}>
            <b>{p.path}</b>
            {p.artifacts.map((a) => (
              <section className="card" key={a.relativePath}>
                <div className="flex gap-3 items-center">
                  <b className="grow">{a.relativePath}</b>
                  {size(a.logicalBytes)}
                  <button
                    disabled={saving}
                    aria-label={"Exclude " + a.relativePath}
                    onClick={() => {
                      toggle([a]);
                      setMessage("");
                    }}
                  >
                    <X />
                  </button>
                </div>
                <p>
                  <strong className={a.risk}>{a.risk}</strong> · {a.reason}
                </p>
                <Evidence artifact={a} />
                <small>RESTORE INSTRUCTIONS</small>
                <p>{a.restore}</p>
              </section>
            ))}
          </section>
        ))}
      </article>
    </dialog>
  );
}

function App() {
  const actionable = useScan(canAct);
  const [review, setReview] = useState(false);
  const {
    report: final,
    live,
    preview,
    changed,
    date,
    cancelling,
    requestId,
    busy,
    root,
    chosen,
    message,
    days,
    count,
    label,
    set,
  } = useScan();
  useEffect(() => {
    void restorePreview();
  }, []);
  const cached =
    !final && preview?.root === root && preview.days === days
      ? preview
      : undefined;
  const r = final || cached?.report;
  const streaming = busy && live.length > 0;
  const projects = streaming ? live : r?.projects;
  const [settings, show] = useState(false);
  const [warnings, W] = useState(false);
  const metrics = [
    [
      HardDrive,
      "Eligible artifacts",
      !streaming && r ? size(r.safeBytes + r.cautionBytes) : "—",
    ],
    [ShieldCheck, "Safe artifacts", !streaming && r ? size(r.safeBytes) : "—"],
    [Clock3, "Stale projects", !streaming && r ? r.staleProjects : "—"],
    [
      Layers3,
      "Ecosystems",
      projects ? new Set(projects.flatMap((p) => p.ecosystems)).size : "—",
    ],
  ] as const;
  return (
    <>
      <header>
        <Radar className="logo" />
        Shredr <span className="grow" />
        <LockKeyhole /> <small>LOCAL ONLY</small>
        <button aria-label="Settings" onClick={() => show(!settings)}>
          <Settings2 />
        </button>
      </header>
      <main>
        {settings && (
          <div className="flex items-center gap-4">
            Mark projects stale after
            <select
              disabled={busy}
              value={days}
              onChange={(e) => {
                localStorage.days = e.target.value;
                set({ days: Number(e.target.value) });
              }}
            >
              {[30, 60, 90, 180, 365].map((d) => (
                <option key={d} value={d}>
                  {d} days
                </option>
              ))}
            </select>{" "}
            Applies to the next scan.
            <button onClick={() => show(false)}>Done</button>
          </div>
        )}
        <div className="flex items-center gap-3">
          <h1>Storage overview</h1>
          <label className="path">
            <FolderOpen />
            <input
              disabled={busy}
              aria-label="Scan folder"
              value={root}
              onChange={(e) => set({ root: e.target.value })}
              placeholder="Choose a folder or enter a path"
              onKeyDown={(e) => {
                if (e.key === "Enter") start();
              }}
            />
            <button disabled={busy} onClick={choose}>
              Browse
            </button>
          </label>
          {r && !busy && (
            <button
              title="Measure all folders again without reuse"
              onClick={() => start(true)}
            >
              Full scan
            </button>
          )}
          {busy ? (
            <button disabled={cancelling} onClick={stop}>
              <Square />
              {cancelling ? "Cancelling…" : "Cancel"}
            </button>
          ) : (
            <button
              className="primary"
              onClick={async () => {
                if (root.trim() || (await choose())) start();
              }}
            >
              <ScanLine />
              {r ? "Rescan" : "Start scan"}
            </button>
          )}
        </div>
        {busy && (
          <div className="loading">
            Scanning · {count.toLocaleString()} directories · {live.length}{" "}
            projects shown · Partial preview
          </div>
        )}
        {final && !busy && !actionable && (
          <div role="status" className="flex items-center gap-3 caution">
            <span className="truncate grow">
              Previous report is read-only · {label}
            </span>
            <button onClick={returnToReport}>Return to report</button>
          </div>
        )}
        {message && (
          <div role="alert" className="caution">
            {message}
          </div>
        )}
        <div className="grid grid-cols-4 gap-3">
          {metrics.map(([Icon, title, value]) => (
            <div key={title} className="card metric">
              <Icon />
              {title}
              <div>{value}</div>
            </div>
          ))}
        </div>
        {streaming ? (
          <Results projects={live} key={requestId} />
        ) : r ? (
          <>
            <div className="report-meta flex items-center gap-3 text-xs text-slate-400">
              {cached ? (
                <strong className="caution">
                  Saved preview · Scan to select
                </strong>
              ) : null}
              <time>
                {new Date(cached?.saved ?? date ?? Date.now()).toLocaleString()}
              </time>
              {!cached && changed !== undefined && <b>{changed} changed</b>}
              {!cached && r.reusedArtifacts > 0 && (
                <b
                  className="safe"
                  title="Artifact folders measured on the previous scan"
                >
                  {r.reusedArtifacts} reused
                </b>
              )}
              {(cached || r.reusedArtifacts > 0 || r.status === "partial") && (
                <strong
                  className="caution"
                  title="Use Full scan for updated logical sizes. Files in use may change."
                >
                  Estimated sizes
                </strong>
              )}
              <span className="truncate grow" title={cached?.root ?? label}>
                {cached ? cached.root : label}
              </span>
              {r.filesScanned.toLocaleString()} files ·{" "}
              {Math.round(r.durationMs)} ms · {r.status}
              {!!r.warnings.length && (
                <button onClick={() => W(!warnings)}>
                  {r.warnings.length} warnings
                </button>
              )}
            </div>
            {warnings && !!r.warnings.length && (
              <div className="overflow-auto max-h-24">
                {r.warnings.map((w, i) => (
                  <p key={i}>{w}</p>
                ))}
              </div>
            )}
            <Results projects={r.projects} key={r.scanId} />
          </>
        ) : (
          <div className="empty">
            <div className="orbit">
              <i />
              <Radar />
              {[FileCode2, Boxes, Braces, Terminal].map((Icon, i) => (
                <Icon key={i} />
              ))}
            </div>
            <h2>
              {busy ? "Looking for projects…" : "Find space in your projects"}
            </h2>
            <p>
              Scan a workspace to see dependencies, build outputs and caches.
              <br />
              Your files stay on this device.
            </p>
            {!busy && (
              <button
                className="primary"
                onClick={async () => {
                  if (await choose()) start();
                }}
              >
                <FolderOpen />
                Choose folder and scan
              </button>
            )}
          </div>
        )}
      </main>
      {review && <Review close={() => setReview(false)} />}
      <footer>
        <ShieldCheck />{" "}
        {chosen.size
          ? chosen.size + " selected · " + size(total([...chosen]))
          : "Logical sizes · Cleanup requires confirmation"}
        <span className="grow" />
        {chosen.size > 0 ? (
          <>
            <button
              disabled={!actionable}
              onClick={() => set({ chosen: new Set() })}
            >
              Clear selection
            </button>
            <button
              disabled={!actionable}
              className="primary"
              onClick={() => setReview(true)}
            >
              Review selection
            </button>
          </>
        ) : r ? (
          "Header checkbox selects safe artifacts only"
        ) : (
          "Shredr 0.3.1"
        )}
      </footer>
    </>
  );
}
createRoot(document.getElementById("root")!).render(<App />);
