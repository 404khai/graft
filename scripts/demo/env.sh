# source this in the recording shell:  source ./env.sh
export DEMO=$HOME/graft-demo                 # demo Root
export WT=$HOME/graft-demo-worktrees         # 16 worktrees for comparison
export GRAFT_HOME=$HOME/.graft-demo-home     # isolated; no spaces in paths
export GRAFT_FS=nfs                         # virtual grafts: create in ~0.1 s
export GRAFT_TELEMETRY=0 DO_NOT_TRACK=1
export PS1='%F{green}$%f '                    # clean zsh prompt for camera
cd "$DEMO" 2>/dev/null || true
