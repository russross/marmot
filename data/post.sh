#!/bin/sh

set -eu

data_dir=$(dirname "$0")
endpoint=${1:-http://127.0.0.1:50051}
destination=~/courses/ross/schedule
staged=$(mktemp "$destination/.placement.XXXXXX")
trap 'test ! -f "$staged" || unlink "$staged"' EXIT
"$data_dir/../ui/make_placement.py" --endpoint "$endpoint" > "$staged"
chmod 644 "$staged"
mv "$staged" "$destination/placement.js"
cp "$data_dir/computingfaculty.py" "$destination/"
exec push
