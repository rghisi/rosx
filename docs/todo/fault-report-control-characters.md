---
priority: normal
date: 2027-01-01
trigger: a task name containing control characters is included in a CPU fault report
---

# Fault reports need control-character escaping

Task names are copied verbatim into fault reports. An unusual argv0 can therefore inject terminal control characters or fake report lines. Escape or sanitize control characters at the reporting boundary and add a regression test for a name containing newline, escape and tab characters.
