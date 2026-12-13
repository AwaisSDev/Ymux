#!/bin/sh
# Tells IndexNow search engines (Bing, which also feeds ChatGPT search, Copilot and
# DuckDuckGo; Yandex; Seznam; Naver) that the site's pages changed, so they re-crawl
# them within minutes instead of days. Run it after a deploy that changes content:
#
#   sh tools/indexnow.sh                       # every page in sitemap.xml
#   sh tools/indexnow.sh https://www.ymux.site/docs   # just these URLs
#
# The key is the name of the <key>.txt file in the site root, which proves we own the site.
set -eu
cd "$(dirname "$0")/.."
host=www.ymux.site
key=$(ls | grep -E '^[0-9a-f]{32}\.txt$' | head -1 | sed 's/\.txt$//')
[ -n "$key" ] || { echo "no IndexNow key file (<32 hex>.txt) in the site root" >&2; exit 1; }

if [ "$#" -gt 0 ]; then
  urls=$(printf '%s\n' "$@")
else
  urls=$(grep -o '<loc>[^<]*</loc>' sitemap.xml | sed 's/<\/*loc>//g')
fi
list=$(printf '%s\n' "$urls" | sed 's/.*/"&"/' | paste -sd, -)
body="{\"host\":\"$host\",\"key\":\"$key\",\"keyLocation\":\"https://$host/$key.txt\",\"urlList\":[$list]}"

echo "Submitting to IndexNow:"; printf '  %s\n' $urls
code=$(curl -s -o /dev/stderr -w '%{http_code}' -X POST https://api.indexnow.org/indexnow \
  -H 'Content-Type: application/json; charset=utf-8' --data "$body")
echo "HTTP $code (200 or 202 means accepted)"
