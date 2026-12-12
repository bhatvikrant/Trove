// Renders Trove's brand images with headless Chrome (see docs/brand.md):
//   app-icon.svg               -> app-icon.png (1024x1024, transparent)
//   scripts/social-preview.html -> docs/social-preview.png (1280x640, GitHub's social preview)
// Then run
//   npx tauri icon app-icon.png
// to regenerate every platform size in src-tauri/icons/.
//
// Run: node scripts/gen-icon.mjs   (CHROME=/path/to/chrome to override)
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = new URL("..", import.meta.url).pathname;
const CHROME = process.env.CHROME ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";

function render(source, out, width, height, background) {
  const profile = mkdtempSync(join(tmpdir(), "trove-brand-"));
  try {
    execFileSync(
      CHROME,
      [
        "--headless=new",
        "--hide-scrollbars",
        "--force-device-scale-factor=1",
        `--window-size=${width},${height}`,
        `--default-background-color=${background}`,
        "--allow-file-access-from-files",
        `--user-data-dir=${profile}`,
        `--screenshot=${join(ROOT, out)}`,
        `file://${join(ROOT, source)}`,
      ],
      { stdio: "ignore" },
    );
  } finally {
    rmSync(profile, { recursive: true, force: true });
  }
  console.log("wrote", out, statSync(join(ROOT, out)).size, "bytes");
}

render("app-icon.svg", "app-icon.png", 1024, 1024, "00000000");
render("scripts/social-preview.html", "docs/social-preview.png", 1280, 640, "FFFFFFFF");
