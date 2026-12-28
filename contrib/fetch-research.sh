#!/usr/bin/env bash
# Fetch the material that docs/research/ was written from.
#
# The clones belong to their authors, and the downloaded issues contain tenant
# ids that people posted in public. Neither is committed: research/ is ignored.
# This script puts each project at the commit the documents name, so that a
# file and line reference in them can be followed.
#
#   contrib/fetch-research.sh            clone the projects
#   contrib/fetch-research.sh --issues   also download their issues (needs gh)
#
# Read what it fetches. Never build, install or run anything from it.
set -euo pipefail

issues=0
case "${1:-}" in
  "") ;;
  --issues) issues=1 ;;
  *) echo "usage: $0 [--issues]" >&2; exit 1 ;;
esac

root="$(cd "$(dirname "$0")/.." && pwd)"
dest="$root/research"
mkdir -p "$dest/issues"

# directory  owner/repository  commit
projects='
cli-microsoft365 pnp/cli-microsoft365 e824287b97ddf1dd4e05ac9e54c2e08a54bb73ef
power-platform-skills microsoft/power-platform-skills 0d81f031a58b778a07e185dd66a0ada2cd526ff2
terraform-provider-power-platform microsoft/terraform-provider-power-platform 2f60a6e16a953775a10ceff380637e1c9c48a1b9
powerplatform-cli-wrapper microsoft/powerplatform-cli-wrapper e6d3ef0d40b9f18b19951b851128a112bb18ba22
PowerPlatform-DataverseClient-Python microsoft/PowerPlatform-DataverseClient-Python e2a1ced8870319f30abb36f69b10be8295195824
PowerPlatform-DataverseServiceClient microsoft/PowerPlatform-DataverseServiceClient 03fa4d1132c90af9f6c08e581119e7407ca61fa7
Dataverse-skills microsoft/Dataverse-skills d4c596ab8607fe4d2093365ff5e260562fa70a62
flowforger tomdam/flowforger 4d178141d4a97ce48ac1dbf096adba90ac63923c
claude-power-automate Wals-pro/claude-power-automate a9676c2f00d1645d55a21013105ccb2745860f20
Microsoft-Power-Automate-CLI adbertram/Microsoft-Power-Automate-CLI 6119a6edd15d67165634f6d96e442ff8f73c783d
power-automate-mcp-server civala-ai/power-automate-mcp-server 3e85c0c575d052cc9e30ec0933b979ab18b14c7f
mcp-power-automate kaael1/mcp-power-automate 841ec1fea73b5cd6c64a673d7c686532e26e839e
PowerAutomate_MCP karenrebecag/PowerAutomate_MCP 2ffa03a268ccd89da93ab74930cdb9e756583911
andrewcharlwood-power-automate-mcp andrewcharlwood/power-automate-mcp e1279b97933f4ee133962b18da2bd017ece96072
user-vik-power-automate-mcp-server user-vik/power-automate-mcp-server 79a7ccdfbb97396ae852c6da3d11aee8c640fccb
Mr-M-tastic-Power-Automate-MCP Mr-M-tastic/Power-Automate-MCP efd4b32f2604fa8daa12979f2398216fe09ea82c
power-automate-mcp diogotoporcov/power-automate-mcp 11fe865642cc13b966894dfa2e5f3780f58eedfc
power-automate-mcp-skills ninihen1/power-automate-mcp-skills 18277338f3e7480ceef728f02b701b338ae8148f
powerplatform-mcp-docs rcb0727/powerplatform-mcp-docs f5d0825358894217f4afc7f7f9056598dd5e0a42
'

while read -r dir repo commit; do
  [ -n "$dir" ] || continue
  if [ -d "$dest/$dir/.git" ]; then
    echo "have    $dir"
    continue
  fi
  echo "fetch   $dir at ${commit:0:9}"
  git init -q "$dest/$dir"
  git -C "$dest/$dir" remote add origin "https://github.com/$repo.git"
  git -C "$dest/$dir" fetch -q --depth 1 origin "$commit"
  git -C "$dest/$dir" checkout -q FETCH_HEAD
done <<EOF
$projects
EOF

[ "$issues" -eq 1 ] || exit 0

command -v gh >/dev/null || { echo "gh is needed for --issues" >&2; exit 1; }

# The documents were written from the issues as they stood on 2026-12-28.
# A later download holds more.
fields='number,title,state,labels,createdAt,closedAt,url,body'
shape='.[] | {number,title,state,labels:[.labels[].name],createdAt,closedAt,url,body}'

all_issues() { # repository  file
  echo "issues  $1"
  gh issue list -R "$1" --state all --limit 1000 --json "$fields" --jq "$shape" \
    >"$dest/issues/$2"
}

all_issues microsoft/terraform-provider-power-platform terraform-pp-all.jsonl
all_issues microsoft/power-platform-skills pp-skills-all.jsonl
all_issues microsoft/PowerPlatform-DataverseClient-Python dataverse-python-all.jsonl
all_issues microsoft/Dataverse-skills dataverse-skills-all.jsonl
all_issues microsoft/PowerPlatform-DataverseServiceClient dataverse-serviceclient-all.jsonl

echo "issues  pnp/cli-microsoft365 (bugs about flows and Power Platform)"
: >"$dest/issues/m365-bugs-flow.raw"
for query in 'flow in:title' '"power automate"' '"power platform"' '"power apps"' \
  'api.flow.microsoft.com' 'api.bap.microsoft.com' 'dataverse'; do
  gh issue list -R pnp/cli-microsoft365 --state all --label bug --search "$query" \
    --limit 300 --json "$fields" --jq "$shape" >>"$dest/issues/m365-bugs-flow.raw"
done
jq -sc 'unique_by(.number) | .[]' "$dest/issues/m365-bugs-flow.raw" \
  >"$dest/issues/m365-bugs-flow.jsonl"
rm "$dest/issues/m365-bugs-flow.raw"

echo "issues  the agent servers"
: >"$dest/issues/mcp-servers.jsonl"
for repo in civala-ai/power-automate-mcp-server kaael1/mcp-power-automate \
  diogotoporcov/power-automate-mcp ninihen1/power-automate-mcp-skills \
  karenrebecag/PowerAutomate_MCP rcb0727/powerplatform-mcp-docs; do
  gh issue list -R "$repo" --state all --limit 200 --json "$fields" \
    --jq ".[] | {repo:\"$repo\",number,title,state,labels:[.labels[].name],createdAt,closedAt,url,body}" \
    >>"$dest/issues/mcp-servers.jsonl"
done
