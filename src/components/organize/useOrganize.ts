// The Organize screen's state, and the order it calls the engine in:
// scan the sources → point at the destination → plan (again on every
// setting) → run → check the originals. The engine does one thing at a
// time, so every call goes through one queue.
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { organize } from "../../api";
import type {
  OrgDetected,
  OrgDisk,
  OrgFolder,
  OrgOptions,
  OrgOriginal,
  OrgProgress,
  OrgRunResult,
  OrgScanInfo,
  OrgScanProgress,
  OrgSummary,
  OrgTrashed,
} from "../../types";
import { DEFAULT_OPTIONS, estimateSecs } from "./model";

export type RunState = "idle" | "running" | "done" | "undoing" | "undone";

export function useOrganize() {
  const [sources, setSources] = useState<string[]>([]);
  const [dest, setDestState] = useState<string | null>(null);
  const [detected, setDetected] = useState<OrgDetected | null>(null);
  const [destDisk, setDestDisk] = useState<OrgDisk | null>(null);
  const [options, setOptions] = useState<OrgOptions>(DEFAULT_OPTIONS);

  const [scanning, setScanning] = useState(false);
  const [scanProgress, setScanProgress] = useState<OrgScanProgress | null>(null);
  const [info, setInfo] = useState<OrgScanInfo | null>(null);
  // The destination the engine's scan points at now.
  const [scannedDest, setScannedDest] = useState<string | null>(null);
  const [readingDest, setReadingDest] = useState(false);

  const [summary, setSummary] = useState<OrgSummary | null>(null);
  const [folders, setFolders] = useState<OrgFolder[] | null>(null);
  const [planning, setPlanning] = useState(false);
  // Bumped whenever the plan is redone, so lists can reload.
  const [planVersion, setPlanVersion] = useState(0);

  const [runState, setRunState] = useState<RunState>("idle");
  const [progress, setProgress] = useState<OrgProgress | null>(null);
  const [result, setResult] = useState<OrgRunResult | null>(null);
  // The plan the run started from: Before & After compares against it.
  const [runPlan, setRunPlan] = useState<OrgSummary | null>(null);

  const [originals, setOriginals] = useState<OrgOriginal[] | null>(null);
  const [checking, setChecking] = useState<{ source: number; done: number; total: number } | null>(null);
  const [trashed, setTrashed] = useState<OrgTrashed[]>([]);
  const [error, setError] = useState<string | null>(null);

  // ---- one engine call at a time
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  const enqueue = useCallback(<T,>(fn: () => Promise<T>): Promise<T> => {
    const p = queue.current.then(fn, fn);
    queue.current = p.catch(() => {});
    return p;
  }, []);

  useEffect(() => {
    const subs = [
      organize.onScan(setScanProgress),
      organize.onRun(setProgress),
      organize.onCheck(setChecking),
    ];
    return () => {
      subs.forEach((s) => s.then((un) => un()));
      // Leaving the screen stops whatever the engine was doing.
      organize.cancel().catch(() => {});
    };
  }, []);

  // ---- scan: whenever the sources change
  const scanGen = useRef(0);
  useEffect(() => {
    const gen = ++scanGen.current;
    setInfo(null);
    setSummary(null);
    setFolders(null);
    setScannedDest(null);
    if (!sources.length) {
      setScanning(false);
      return;
    }
    setScanning(true);
    setScanProgress(null);
    setError(null);
    organize.cancel().catch(() => {});
    const target = dest ?? "";
    enqueue(() => (gen === scanGen.current ? organize.scan(sources, target) : Promise.resolve(null)))
      .then((i) => {
        if (gen !== scanGen.current || !i) return;
        setInfo(i);
        setScannedDest(target);
      })
      .catch((e) => gen === scanGen.current && !String(e).includes("Stopped") && setError(String(e)))
      .finally(() => gen === scanGen.current && setScanning(false));
    // `dest` is read once here; a later change is handled by set_dest below.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sources, enqueue]);

  // ---- destination: what's there, and point the scan at it
  const setDest = useCallback((d: string | null) => {
    setDestState(d);
    setDetected(null);
    setDestDisk(null);
    if (!d) return;
    organize.detect(d).then(setDetected).catch((e) => setError(String(e)));
    organize.disk(d).then(setDestDisk).catch(() => {});
    organize.trashed(d).then(setTrashed).catch(() => setTrashed([]));
  }, []);

  // A destination read from its library file or folder names brings its layout.
  useEffect(() => {
    if (detected?.kind === "trove") setOptions((o) => ({ ...o, layout: detected.manifest.layout }));
    else if (detected?.kind === "inferred") setOptions((o) => ({ ...o, layout: detected.layout }));
  }, [detected]);

  const destGen = useRef(0);
  useEffect(() => {
    if (!dest || !info || scanning || scannedDest === dest) return;
    const gen = ++destGen.current;
    setReadingDest(true);
    enqueue(() => organize.setDest(dest))
      .then((i) => {
        if (gen !== destGen.current) return;
        setInfo(i);
        setScannedDest(dest);
      })
      .catch((e) => setError(String(e)))
      .finally(() => gen === destGen.current && setReadingDest(false));
  }, [dest, info, scanning, scannedDest, enqueue]);

  // ---- plan: whenever a setting changes (not while a run is going)
  const planGen = useRef(0);
  const ready = !!dest && !!info && scannedDest === dest && !scanning;
  useEffect(() => {
    // A finished run keeps its numbers on screen until Done; the plan is redone after.
    if (!ready || runState === "running" || runState === "undoing" || runState === "done") return;
    const gen = ++planGen.current;
    setPlanning(true);
    const t = setTimeout(() => {
      enqueue(async () => {
        if (gen !== planGen.current) return;
        const s = await organize.plan(options);
        const f = await organize.folders();
        if (gen !== planGen.current) return;
        setSummary(s);
        setFolders(f);
        setPlanVersion((v) => v + 1);
      })
        .catch((e) => setError(String(e)))
        .finally(() => gen === planGen.current && setPlanning(false));
    }, 120);
    return () => clearTimeout(t);
  }, [ready, options, runState, enqueue]);

  // ---- run
  const checkOriginals = useCallback(() => {
    setOriginals(null);
    setChecking(null);
    return enqueue(() => organize.checkOriginals())
      .then(setOriginals)
      .catch((e) => setError(String(e)))
      .finally(() => setChecking(null));
  }, [enqueue]);

  const start = useCallback(async () => {
    if (!summary || !dest) return;
    setRunPlan(summary);
    setProgress(null);
    setResult(null);
    setOriginals(null);
    setError(null);
    setRunState("running");
    try {
      const r = await enqueue(() => organize.run());
      setResult(r);
      setRunState("done");
      if (!r.stopped) checkOriginals();
    } catch (e) {
      setError(String(e));
      setRunState("idle");
    }
  }, [summary, dest, enqueue, checkOriginals]);

  const stop = useCallback(() => {
    organize.cancel().catch(() => {});
  }, []);

  /** Read the destination again and re-plan: after a run, what it added is "already there". */
  const refresh = useCallback(() => {
    if (!dest) return;
    organize.detect(dest).then(setDetected).catch(() => {});
    organize.disk(dest).then(setDestDisk).catch(() => {});
    setScannedDest(null);
  }, [dest]);

  const finish = useCallback(() => {
    setRunState("idle");
    setResult(null);
    setRunPlan(null);
    setProgress(null);
    setOriginals(null);
    // Sources sent to the Trash are gone: scan what's left.
    const inTrash = new Set(trashed.map((t) => t.original));
    const left = sources.filter((s) => !inTrash.has(s));
    // A move took files out of the sources, so they're read again.
    if (left.length !== sources.length || options.mode === "move") setSources(left);
    else refresh();
  }, [sources, trashed, refresh, options.mode]);

  const undo = useCallback(async () => {
    if (!dest || !result) return;
    setRunState("undoing");
    try {
      const u = await enqueue(() => organize.undo(dest, result.id));
      if (u.failures.length) setError(`${u.failures.length} files couldn't be put back: ${u.failures[0].error}`);
      setRunState("undone");
      setOriginals(null);
      refresh();
    } catch (e) {
      setError(String(e));
      setRunState("done");
    }
  }, [dest, result, enqueue, refresh]);

  const trash = useCallback(
    async (source: string) => {
      if (!dest) return;
      await organize.trash(source, dest);
      setTrashed(await organize.trashed(dest));
    },
    [dest]
  );

  const putBack = useCallback(
    async (source: string) => {
      if (!dest) return;
      await organize.putBack(source, dest);
      setTrashed(await organize.trashed(dest));
    },
    [dest]
  );

  // ---- derived
  const sameDisk = useMemo(
    () => !!info?.sources.length && destDisk?.device != null && info.sources.every((s) => s.device === destDisk.device),
    [info, destDisk]
  );
  const write = summary?.write ?? { files: 0, bytes: 0 };
  const secs = estimateSecs(write, sameDisk, options.mode);
  const need = options.mode === "move" && sameDisk ? 0 : write.bytes;
  const free = destDisk?.free ?? null;
  const spaceOk = free == null || need + Math.min(512e6, free / 10) <= free;

  return {
    sources,
    setSources,
    dest,
    setDest,
    detected,
    destDisk,
    options,
    setOptions,
    scanning,
    scanProgress,
    info,
    readingDest,
    ready,
    summary,
    folders,
    planning,
    planVersion,
    runState,
    progress,
    result,
    runPlan,
    originals,
    checking,
    checkOriginals,
    trashed,
    error,
    setError,
    start,
    stop,
    finish,
    undo,
    trash,
    putBack,
    sameDisk,
    secs,
    need,
    free,
    spaceOk,
  };
}

export type Organize = ReturnType<typeof useOrganize>;
