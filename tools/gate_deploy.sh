#!/bin/zsh
# Gated deploy of individual Studio web files to the duck, with drift check, backup and rollback.
# Unlike deploy_to_duck.py it needs no sudo: the live web folder is owned by radxa.
#
#   tools/gate_deploy.sh <gate-name> web/styles.css web/tokens.css ...   (paths relative to the repo root)
#   tools/gate_deploy.sh --rollback <gate-name>
#   DUCK=radxa@<duck-ip> tools/gate_deploy.sh ...                  (default radxa@duck-c4ef.local)
#
# Drift check: a live file must match the last copy this script deployed (kept in .deployed/),
# or the committed version if never deployed. Backups go to ~/studio-backups/gate-<name> on the duck.
set -e
H=${DUCK:-radxa@duck-c4ef.local}
cd "$(dirname "$0")/.."
W=$(ssh -o BatchMode=yes $H 'readlink -f /opt/microduck/software/current/studio/web')
[ -n "$W" ] || { echo "Cannot resolve Studio web folder on $H"; exit 1; }
if [ "$1" = "--rollback" ]; then
  ssh -o BatchMode=yes $H "cd ~/studio-backups/gate-$2 && cp -p * $W/ && ls"; echo "ROLLED BACK gate-$2"; exit 0
fi
G=$1; shift
for f in "$@"; do
  n=${f#web/}
  case "$f" in
    *.css) python3 - "$f" <<'PY' || { echo "CSS CHECK FAIL $f"; exit 1; }
import sys,re; s=re.sub(r'/\*.*?\*/','',open(sys.argv[1]).read(),flags=re.S); d=0
for ch in s:
    d += ch=='{'; d -= ch=='}'
    if d<0: sys.exit(1)
sys.exit(1 if d else 0)
PY
    ;;
    *.js) node --check "$f" || exit 1 ;;
  esac
  if [ -f ".deployed/$n" ]; then want=$(md5 -q ".deployed/$n"); else want=$(git show HEAD:"$f" 2>/dev/null | md5 -q || echo none); fi
  have=$(ssh -o BatchMode=yes $H "md5sum $W/$n 2>/dev/null" | cut -d' ' -f1)
  [ "$want" = "$have" ] || { echo "DRIFT on $n (live != last deployed), abort"; exit 1; }
done
ssh -o BatchMode=yes $H "mkdir -p ~/studio-backups/gate-$G && cd $W && cp -p ${(j: :)${@#web/}} ~/studio-backups/gate-$G/"
scp -q "$@" $H:$W/
mkdir -p .deployed; for f in "$@"; do cp "$f" ".deployed/${f#web/}"; done
host=${H#*@}; for f in "$@"; do n=${f#web/}; echo "deployed $n -> HTTP $(curl -s -o /dev/null -w '%{http_code}' "http://$host:8000/$n")"; done
