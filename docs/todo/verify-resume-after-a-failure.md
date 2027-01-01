---
priority: low
date: 2027-01-01
trigger: a flaky case late in a verify run costs a full rerun again
---

# Resume verify after a failure

`verify` stops at the first failure. Record a result for each port and head, so a rerun on the same clean head can skip the ports that passed.
