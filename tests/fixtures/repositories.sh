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

# Every kind of change
repository changes main
cd changes
mkdir sub
for name in modified both deleted removed renamed typed; do
    printf '%s\n' "$name" 2 3 4 5 6 7 8 > "$name"
done
echo a > sub/inner
git add .
git commit -q -m files
echo more >> modified
git add modified
echo staged >> both
git add both
echo unstaged >> both
rm deleted
git rm -q removed
git mv renamed "DU 日本語 name"
ln -sf both typed
echo b >> sub/inner
printf '1\n2\n' > added
git add added
touch 'UU untracked' untracked
mkdir directory
touch directory/1 directory/2
cd ..

# A merge with conflicts of several kinds
repository conflict main
cd conflict
echo base > both
echo base > "deleted 日本語"
git add .
git commit -q -m base
git checkout -q -b theirs
echo theirs > both
echo theirs > "deleted 日本語"
echo theirs > new
git add .
git commit -q -m theirs
git checkout -q main
echo ours > both
git rm -q "deleted 日本語"
echo ours > new
git add .
git commit -q -m ours
git merge -q theirs > /dev/null 2>&1 || true
cd ..

# Filters of the repository itself, which would make its file look changed. The
# name of the second one can't be turned off.
for name in upper a=b; do
    repository "filter-$name" main
    echo hi > "filter-$name/file"
    echo "file filter=$name" > "filter-$name/.gitattributes"
    git -C "filter-$name" add .
    git -C "filter-$name" commit -q -m files
    git -C "filter-$name" config "filter.$name.clean" 'tr a-z A-Z'
    touch -t 203001010000 "filter-$name/file"
done

# Conflicts in files whose names differ only in spaces or in bytes that aren't
# UTF-8. They are in the index alone, since not every file system takes them.
repository conflict-names main
object=$(echo x | git -C conflict-names hash-object -w --stdin)
for name in 'a  b' 'a b' 'file-\357\277\275' 'file-\376' 'file-\377' 'line\nname' 'tab\tname'; do
    for stage in 1 2 3; do
        printf "100644 $object $stage\t$name\0"
    done
done | git -C conflict-names update-index -z --index-info

# tracking <name> <commits ahead of the upstream> <commits behind it>
tracking() {
    repository "tracking-$1" main
    git -C "tracking-$1" branch -q base
    git -C "tracking-$1" branch -q --set-upstream-to=base
    for _ in $2; do git -C "tracking-$1" commit -q --allow-empty -m ahead; done
    git -C "tracking-$1" checkout -q base
    for _ in $3; do git -C "tracking-$1" commit -q --allow-empty -m behind; done
    git -C "tracking-$1" checkout -q main
}
tracking ahead '1 2' ''
tracking behind '' '1 2 3'
tracking diverged '1 2' '1'
tracking even '' ''
tracking gone '1' ''
git -C tracking-gone branch -q -D base

# Names that change in a URL or when cut
for name in 'root dir #1%' 'root back\slash' 'root とても長い名前🎉'; do
    repository "$name" main
done
