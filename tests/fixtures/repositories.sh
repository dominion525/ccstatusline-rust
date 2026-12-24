# Builds the directories that the git cases of parity.json run in, under $1.
# Names and dates are fixed so that commit ids are too.
set -e
urls=$(cd "$(dirname "$0")" && pwd)/remote-urls.txt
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

# A repository for each URL that its origin can have
number=0
while IFS= read -r url; do
    number=$((number + 1))
    cp -R unborn "remote-url-$number"
    git -C "remote-url-$number" remote add origin "$url"
done < "$urls"

# remotes <name> <remote> <repository>...
remotes() {
    directory="remotes-$1"
    repository "$directory" main
    shift
    while [ $# -gt 0 ]; do
        # Not by `git remote add`, which takes no name inside another
        git -C "$directory" config "remote.$1.url" "https://github.com/$2.git"
        git -C "$directory" config "remote.$1.fetch" "+refs/heads/*:refs/remotes/$1/*"
        shift 2
    done
}
# tracks <directory> <remote>
tracks() {
    git -C "$1" update-ref "refs/remotes/$2/main" HEAD
    git -C "$1" config branch.main.remote "$2"
    git -C "$1" config branch.main.merge refs/heads/main
}
remotes both origin me/repo upstream them/repo fork me/repo
remotes renamed origin me/repo upstream me/original
remotes same origin me/repo upstream me/repo fork them/repo
remotes inverted origin them/repo fork me/repo
remotes not-inverted origin me/repo fork me/repo
remotes tracked origin me/repo other them/repo
tracks remotes-tracked other
# A tag that makes the name of the tracked branch ambiguous
git -C remotes-tracked tag other/main
remotes nested origin me/repo team x/y team/up them/repo
tracks remotes-nested team/up
# The remote named upstream leads to no repository, so the tracked one counts
remotes unreadable origin me/repo upstream nothing
tracks remotes-unreadable origin

# review <name> <url of origin>
review() {
    repository "review-$1" main
    git -C "review-$1" config remote.origin.url "$2"
}
review gitlab https://gitlab.com/group/sub/repo.git
review port https://Code.Example:8443/o/r.git
review ssh git@Work:o/r.git
review branch https://github.com/o/r.git
# A name that looks like an option, which git branch refuses
git -C review-branch update-ref refs/heads/--web HEAD
git -C review-branch symbolic-ref HEAD refs/heads/--web

# Branches of a remote
branch_of_remote() {
    cp -R "$1" "branch-$2"
    git -C "branch-$2" config remote.origin.url git@github.com:me/repo.git
}
branch_of_remote slash slash
branch_of_remote detached detached
branch_of_remote main emoji
git -C branch-emoji checkout -q -b '👩‍💻tools/🇨🇳x/é(1)!%/とても長い名前'

git -C main worktree add -q -b emoji '../👩‍💻worktree'

# What follows needs jj itself. Cases that use it are skipped without it
command -v jj > /dev/null || exit 0
export JJ_CONFIG="$PWD/jj.toml" JJ_TIMESTAMP=2025-01-01T00:00:00Z JJ_OP_TIMESTAMP=2025-01-01T00:00:00Z
printf 'ui.color = "always"\nuser.name = "t"\nuser.email = "t@example.com"\n' > jj.toml
count=0
# Another seed for each command, so that IDs are fixed but differ
run_jj() {
    count=$((count + 1))
    JJ_RANDOMNESS_SEED=$count jj --quiet "$@"
}
jj_in() {
    directory=$1
    shift
    run_jj -R "$directory" "$@"
}
jj_repository() {
    run_jj git init --no-colocate "$1"
}

jj_repository jj-plain
mkdir jj-plain/sub
echo a > jj-plain/sub/file
jj_in jj-plain describe -m '日本語 first line
second line'

jj_repository jj-empty

# A merge of two changes with bookmarks, one with two of them
jj_repository jj-merge
jj_in jj-merge describe -m left
jj_in jj-merge bookmark create -r @ left another
jj_in jj-merge new 'root()' -m right
jj_in jj-merge bookmark create -r @ right
jj_in jj-merge new left right -m merge
jj_in jj-merge new

# A bookmark that is ahead of its remote, and one that is only there
git clone -q --bare main jj-origin.git
git -C jj-origin.git branch -q theirs
run_jj git clone --no-colocate "$PWD/jj-origin.git" jj-remote
jj_in jj-remote describe -m ahead
jj_in jj-remote bookmark set main -r @

cd jj-plain
run_jj workspace add --name 'second one' ../jj-second
cd ..
jj_in jj-second describe -m second

run_jj git init --colocate jj-colocated
echo a > jj-colocated/file
jj_in jj-colocated commit -m committed
jj_in jj-colocated bookmark create -r @- main

# Names that jj quotes
jj_repository jj-names
jj_in jj-names bookmark create -r @ '日本語' '"with space"' 'a+b'
jj_in jj-names describe -m '"quoted"	tab \ and `code`  '

# Every kind of change, not known to jj yet
jj_repository jj-changes
(
    cd jj-changes
    for name in modified deleted renamed; do printf '%s\n' "$name" 2 3 4 5 6 7 8 > "$name"; done
)
jj_in jj-changes commit -m files
(
    cd jj-changes
    printf 'x\ny\n' >> modified
    rm deleted
    mv renamed '9 insertions(+), 8 deletions(-)'
    printf 'a\nb\nc' > '日本語 added'
    printf '\0\1\2' > binary
)
