// In-app updates. Trove asks GitHub for latest.json, which the release
// workflow publishes beside each DMG; the plugin compares versions and checks
// the download's signature before replacing the app. The request carries
// nothing about the library: it's a plain GET for a public file.
import { check, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import { dismissToast, showToast } from "./toast";

const AUTO_KEY = "trove.updates.auto";

const inTauri = () => "__TAURI_INTERNALS__" in window;

/** Whether Trove checks for a new version when it opens. On unless turned off. */
export function autoCheckEnabled() {
  return localStorage.getItem(AUTO_KEY) !== "0";
}

export function setAutoCheck(on: boolean) {
  localStorage.setItem(AUTO_KEY, on ? "1" : "0");
}

// One check at a time: the launch check and a "Check now" click can overlap.
let inFlight: Promise<void> | null = null;
// The version already offered this session, so a second check doesn't stack
// a second identical toast on the first.
let offered: string | null = null;

/**
 * Look for a newer release and offer it in a toast. A manual check reports
 * every outcome; the launch check stays quiet unless there's something to
 * install, because an offline Mac is the normal case for this app.
 */
export function checkForUpdates({ manual }: { manual: boolean }): Promise<void> {
  if (!inTauri()) return Promise.resolve();
  if (!inFlight) {
    inFlight = run(manual).finally(() => {
      inFlight = null;
    });
  }
  return inFlight;
}

async function run(manual: boolean) {
  let update: Update | null;
  try {
    update = await check();
  } catch (e) {
    console.warn("update check failed", e);
    if (manual) {
      showToast("Couldn’t reach GitHub to check for updates", { kind: "error" });
    }
    return;
  }
  if (!update) {
    if (manual) showToast("Trove is up to date", { kind: "success" });
    return;
  }
  if (offered === update.version && !manual) return;
  offered = update.version;
  const found = update;
  showToast(`Trove ${found.version} is available`, {
    duration: 0,
    action: { label: "Install and restart", onClick: () => void install(found) },
  });
}

let installing = false;

async function install(update: Update) {
  if (installing) return;
  installing = true;
  const progress = showToast(`Downloading Trove ${update.version}…`, {
    duration: 0,
  });
  try {
    await update.downloadAndInstall();
    await relaunch();
  } catch (e) {
    console.warn("update install failed", e);
    dismissToast(progress);
    showToast(
      "The update didn’t install. Download it from GitHub instead.",
      { kind: "error", duration: 6000 }
    );
    installing = false;
  }
}

/** Run the launch check, if it's on, once the app has settled. */
export function scheduleLaunchCheck() {
  // `tauri dev` reports the version in tauri.conf.json, which is usually the
  // last release; offering it back to a developer is noise.
  if (import.meta.env.DEV || !inTauri() || !autoCheckEnabled()) return;
  // Opening a folder starts a scan; let that get going first.
  window.setTimeout(() => void checkForUpdates({ manual: false }), 5000);
}
