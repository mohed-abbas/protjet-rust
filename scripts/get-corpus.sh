#!/usr/bin/env bash
# Downloads the subject and its public test corpus into palestre-spec/, which git ignores.
# Does nothing if the folder is already there.
set -euo pipefail
CDPATH='' cd -- "$(dirname -- "$0")/.."

# Always the same version, so that the tests give the same result everywhere. To follow a
# new version of the subject, change this line.
revision=686899d1a0143c894fb38209ba57f41d1b3ade96

if [ -e palestre-spec ]; then
    echo "palestre-spec/ is already there"
    exit 0
fi

# Under another name until it is complete.
rm -rf palestre-spec.tmp
git clone --quiet https://github.com/haveneer-training/palestre palestre-spec.tmp
git -C palestre-spec.tmp checkout --quiet "$revision"
mv palestre-spec.tmp palestre-spec
echo "palestre-spec/ downloaded, at ${revision:0:7}"
