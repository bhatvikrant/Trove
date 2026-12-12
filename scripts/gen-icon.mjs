// Renders the master icon (app-icon.svg) to a 1024x1024 app-icon.png with a
// transparent background, using headless Chrome. Then run
//   npx tauri icon app-icon.png
// to regenerate every platform size in src-tauri/icons/. See docs/brand.md.
//
// Run: node scripts/gen-icon.mjs   (CHROME=/path/to/chrome to override)
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = new URL("..", import.meta.url).pathname;
const SVG = join(ROOT, "app-icon.svg");
const PNG = join(ROOT, "app-icon.png");
const CHROME = process.env.CHROME ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";

const profile = mkdtempSync(join(tmpdir(), "trove-icon-"));
try {
  execFileSync(
    CHROME,
    [
      "--headless=new",
      "--hide-scrollbars",
      "--force-device-scale-factor=1",
      "--window-size=1024,1024",
      "--default-background-color=00000000",
      `--user-data-dir=${profile}`,
      `--screenshot=${PNG}`,
      `file://${SVG}`,
    ],
    { stdio: "ignore" },
  );
} finally {
  rmSync(profile, { recursive: true, force: true });
}
console.log("wrote app-icon.png", statSync(PNG).size, "bytes");
