#!/usr/bin/env bash
# Downloads the subject and its public test corpus into palestre-spec/, which git ignores.
# Changes nothing if the folder is already there, but says so if it is another version.
set -euo pipefail
CDPATH='' cd -- "$(dirname -- "$0")/.."

# Always the same version, so that the tests give the same result everywhere. To follow a
# new version of the subject, change this line.
revision=686899d1a0143c894fb38209ba57f41d1b3ade96

if [ -e palestre-spec ]; then
    if [ ! -d palestre-spec/corpus ]; then
        echo "palestre-spec/ has no corpus/: move it away, then run this script again" >&2
        exit 1
    fi
    # Without its own .git, git would answer for our repository.
    if [ ! -e palestre-spec/.git ]; then
        echo "note: palestre-spec/ is not a git clone, so its version is unknown" >&2
        exit 0
    fi
    current=$(git -C palestre-spec rev-parse HEAD)
    if [ "$current" = "$revision" ]; then
        echo "palestre-spec/ is already there, at ${revision:0:7}"
    else
        echo "note: palestre-spec/ is at ${current:0:7}, but CI uses ${revision:0:7}. To get the same:" >&2
        echo "  git -C palestre-spec fetch && git -C palestre-spec checkout $revision" >&2
    fi
    exit 0
fi

# Under another name until it is complete.
rm -rf palestre-spec.tmp
git clone --quiet https://github.com/haveneer-training/palestre palestre-spec.tmp
git -C palestre-spec.tmp checkout --quiet "$revision"
mv palestre-spec.tmp palestre-spec
echo "palestre-spec/ downloaded, at ${revision:0:7}"
