#!/bin/sh
# Master the ISO9660 image the rxiso engine tests and the iso_flow
# integration case read. The image is committed; this script reproduces
# it byte for byte with the same tool version.
#
# Captured with xorriso 1.5.6 (libburnia), "-as mkisofs -iso-level 1
# -no-pad". Every source file is touched to the epoch and
# SOURCE_DATE_EPOCH=0 pins the descriptor dates, so two runs give one
# image. The binary file carries a per-block pattern (block i is 2048
# copies of byte (37*i + 11) mod 256) so a wrong or swapped block shows
# in every byte. The tests know every name, size and byte from this tree.
#
# usage: generate.sh [output-dir]   (default: the script's own directory)
set -eu

out=${1:-$(cd "$(dirname "$0")" && pwd)}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

command -v xorriso >/dev/null 2>&1 || { echo "missing tool: xorriso" >&2; exit 1; }
command -v awk >/dev/null 2>&1 || { echo "missing tool: awk" >&2; exit 1; }

src=$work/src
mkdir -p "$src/nested" "$src/many"

printf 'hello from the disc\n' >"$src/hello.txt"
printf 'init config\n' >"$src/init.cfg"
: >"$src/empty.txt"
printf 'shell stub\n' >"$src/shell"
printf 'a longer name that gets cut\n' >"$src/longer_name.text"
printf 'deep text\n' >"$src/nested/deep.txt"

# LC_ALL=C keeps awk on raw bytes: a UTF-8 locale would encode
# characters above 127 as two bytes and skew the block pattern.
LC_ALL=C awk 'BEGIN {
    for (i = 1; i <= 100; i++)
        printf "readme line %03d ------------------------------------------------------------\n", i
}' >"$src/readme.txt"

LC_ALL=C awk 'BEGIN {
    for (i = 0; i < 5; i++) {
        v = (i * 37 + 11) % 256
        for (j = 0; j < 2048; j++)
            printf "%c", v
    }
}' >"$src/data.bin"

i=1
while [ "$i" -le 60 ]; do
    printf 'filler %d\n' "$i" >"$src/many/f$i.txt"
    i=$((i + 1))
done

find "$src" -exec touch -d @0 {} +

SOURCE_DATE_EPOCH=0 xorriso -as mkisofs \
    -iso-level 1 -no-pad -V ROSXISO \
    -o "$out/rosx-test.iso" "$src" >/dev/null

ls -l "$out/rosx-test.iso"
