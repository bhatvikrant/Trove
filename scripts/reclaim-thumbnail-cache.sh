#!/bin/bash
# Reclaim disk space from Trove's thumbnail cache.
#
# Trove caches every thumbnail and preview it generates under
#   ~/Library/Application Support/com.trove.app/thumbnails
# keyed by a hash of the source path, so the cache accumulated across every
# folder ever opened and nothing ever removed the entries left behind. Builds
# from v0.1.1 keep the cache inside a budget on their own; this script is for
# cleaning up a cache that grew before that, without waiting for a launch.
#
# It only ever deletes *.jpg files directly inside the thumbnails directory —
# the files Trove's thumbnailer creates. It never reads or writes
# index.sqlite, which lives in the parent directory and holds the real data
# (favourites, face names, captions). Every file it deletes is derived and is
# regenerated on demand the next time you look at that photo.
#
# Usage:
#   ./scripts/reclaim-thumbnail-cache.sh                 # report only
#   ./scripts/reclaim-thumbnail-cache.sh --prune         # trim to 1 GB, newest kept
#   ./scripts/reclaim-thumbnail-cache.sh --prune --budget-mb 256
#   ./scripts/reclaim-thumbnail-cache.sh --all           # empty the cache
set -euo pipefail

CACHE="${TROVE_CACHE_DIR:-$HOME/Library/Application Support/com.trove.app/thumbnails}"
BUDGET_MB=1024
MODE=report

while [ $# -gt 0 ]; do
  case "$1" in
    --prune)     MODE=prune; shift ;;
    --all)       MODE=all; shift ;;
    --budget-mb) BUDGET_MB="$2"; shift 2 ;;
    -h|--help)   sed -n '2,26p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
done

case "$BUDGET_MB" in
  ''|*[!0-9]*) echo "--budget-mb must be a whole number of megabytes, got '$BUDGET_MB'" >&2; exit 2 ;;
esac

# Refuse to point at anything that isn't the thumbnail cache, so a stray
# TROVE_CACHE_DIR can't turn this into a general-purpose file deleter.
if [ "$(basename "$CACHE")" != "thumbnails" ]; then
  echo "refusing: '$CACHE' is not a directory named 'thumbnails'" >&2
  exit 1
fi
if [ ! -d "$CACHE" ]; then
  echo "no thumbnail cache at $CACHE — nothing to do"
  exit 0
fi

if pgrep -x Trove >/dev/null 2>&1 \
  || pgrep -x trove >/dev/null 2>&1 \
  || pgrep -f 'target/(debug|release)/trove' >/dev/null 2>&1; then
  echo "Trove is running. Quit it first: it may be writing thumbnails right now," >&2
  echo "and it trims the cache itself at launch and after each folder scan." >&2
  exit 1
fi

bytes() { find "$CACHE" -maxdepth 1 -type f -name '*.jpg' -print0 \
  | xargs -0 -r stat -f '%z' 2>/dev/null | awk '{s+=$1} END{print s+0}'; }
count() { find "$CACHE" -maxdepth 1 -type f -name '*.jpg' | wc -l | tr -d ' '; }
human() { awk -v b="$1" 'BEGIN{
  if (b >= 1e9) printf "%.2f GB", b/1e9
  else if (b >= 1e6) printf "%.1f MB", b/1e6
  else printf "%.0f KB", b/1e3 }'; }

before_b=$(bytes); before_n=$(count)
echo "cache: $before_n thumbnails, $(human "$before_b")  ($CACHE)"

case "$MODE" in
  report)
    echo
    echo "Nothing deleted. Re-run with --prune to trim to ${BUDGET_MB} MB (keeping the"
    echo "most recently used), or --all to empty the cache."
    exit 0
    ;;
  all)
    find "$CACHE" -maxdepth 1 -type f -name '*.jpg' -delete
    rm -rf "$CACHE/.qltmp"
    ;;
  prune)
    budget=$((BUDGET_MB * 1024 * 1024))
    # Oldest mtime first; mtime is Trove's "last served" stamp. Delete from the
    # top of that list until the remaining bytes fit the budget.
    find "$CACHE" -maxdepth 1 -type f -name '*.jpg' -print0 \
      | xargs -0 -r stat -f '%m%t%z%t%N' \
      | sort -n -t "$(printf '\t')" -k1,1 \
      | awk -F'\t' -v total="$before_b" -v budget="$budget" '
          { if (total <= budget) exit
            print $3; total -= $2 }' \
      | tr '\n' '\0' \
      | xargs -0 -r rm -f
    rm -rf "$CACHE/.qltmp"
    ;;
esac

after_b=$(bytes); after_n=$(count)
echo "after:  $after_n thumbnails, $(human "$after_b")"
echo "freed:  $((before_n - after_n)) files, $(human "$((before_b - after_b))")"
echo
echo "index.sqlite untouched — favourites, face names and captions are intact."
