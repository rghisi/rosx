#!/usr/bin/env bash
set -u

if [ "$#" -eq 0 ]; then
  echo "usage: ste-lint.sh <file...>" >&2
  exit 2
fi

status=0
for file in "$@"; do
  awk -v file="${file}" '
    function flag(level, line, message) {
      printf "%s %s:%d: %s\n", level, file, line, message
      if (level == "ERROR") errors++
    }
    function check_sentence(text, line,    plain, count, words, i, lower) {
      gsub(/^[ \t]+|[ \t]+$/, "", text)
      if (text == "") return
      plain = text
      count = split(plain, words, /[ \t]+/)
      lower = " " tolower(plain) " "
      if (count > 25) flag("ERROR", line, "sentence has " count " words; the limit is 25: \"" substr(text, 1, 60) "...\"")
      if (match(lower, /[a-z]n'"'"'t[^a-z]|[a-z]'"'"'(re|ve|ll|d|m)[^a-z]/)) flag("ERROR", line, "contraction; write the full words")
      if (match(lower, /[^a-z](should|could|would|might|may|ought|shall)[^a-z]/)) flag("ERROR", line, "modal \"" substr(lower, RSTART + 1, RLENGTH - 2) "\"; use must, must not or can")
      if (match(lower, /[^a-z](e\.g\.|i\.e\.|etc\.?|and\/or)([^a-z]|$)/)) flag("ERROR", line, "abbreviation \"" substr(lower, RSTART + 1, RLENGTH - 1) "\"; write the words")
      if (match(lower, /[^a-z](is|are|was|were|be|been|being) [a-z]+(ed|en)[^a-z]/)) flag("WARN", line, "possible passive voice: \"" substr(lower, RSTART + 1, RLENGTH - 2) "\"")
      if (match(lower, /[^a-z](will|going to)[^a-z]/)) flag("WARN", line, "future tense; use the present tense")
      if (index(text, ";") > 0) flag("WARN", line, "semicolon; one sentence gives one instruction")
    }
    BEGIN { fence = 0; paragraph = 0; errors = 0 }
    {
      raw = $0
      if (raw ~ /^```/) { fence = !fence; next }
      if (fence) next
      if (raw ~ /^<!--.*-->[ \t]*$/ || raw ~ /^[ \t]*$/ || raw ~ /^#/ || raw ~ /^---+[ \t]*$/ || raw ~ /^_Generated/) {
        if (paragraph > 6) flag("ERROR", NR - 1, "paragraph has " paragraph " sentences; the limit is 6")
        paragraph = 0
        next
      }
      if (raw ~ /^[ \t]*([-*]|[0-9]+\.)[ \t]+/) {
        if (paragraph > 6) flag("ERROR", NR - 1, "paragraph has " paragraph " sentences; the limit is 6")
        paragraph = 0
      }
      gsub(/`[^`]*`/, "X", raw)
      gsub(/\[[^]]*\]\([^)]*\)/, "link", raw)
      gsub(/https?:\/\/[^ ]+/, "link", raw)
      gsub(/^[ \t]*([-*]|[0-9]+\.)[ \t]+/, "", raw)
      n = split(raw, parts, /[.!?]+[ \t]+/)
      for (i = 1; i <= n; i++) {
        sentence = parts[i]
        if (sentence ~ /[A-Za-z]/) { check_sentence(sentence, NR); paragraph++ }
      }
    }
    END {
      if (paragraph > 6) flag("ERROR", NR, "paragraph has " paragraph " sentences; the limit is 6")
      exit (errors > 0)
    }
  ' "${file}" || status=1
done
exit "${status}"
