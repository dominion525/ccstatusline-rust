# Builds the directories that the git cases of parity.json run in, under $1.
# Names and dates are fixed so that commit ids are too.
set -e
cd "$1"
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.com GIT_AUTHOR_DATE='2025-01-01T00:00:00Z'
export GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.com GIT_COMMITTER_DATE='2025-01-01T00:00:00Z'

# repository <directory> <branch>
repository() {
    git init -q -b "$2" "$1"
    git -C "$1" commit -q --allow-empty -m init
}

mkdir outside
repository main main
mkdir main/sub
git -C main worktree add -q -b linked ../worktree
git init -q -b unborn unborn
repository slash "feature/日本語#1"
repository tagged release
git -C tagged tag release
repository other main
git -C other symbolic-ref HEAD refs/other/x
repository detached main
git -C detached checkout -q --detach

# A .git file that leads nowhere, inside a repository
mkdir main/malformed
echo 'not a gitfile' > main/malformed/.git

# A bare repository dressed up as one with a work tree
git init -q --bare -b main planted/repo.git
git -C planted/repo.git config core.bare false
git -C planted/repo.git config core.worktree ..

# jj isn't needed: git-branch only asks whether `jj root` prints something
mkdir -p colocated/.jj bin
printf '#!/bin/sh\necho /workspace\n' > bin/jj
chmod +x bin/jj
repository colocated main
git -C colocated checkout -q --detach
