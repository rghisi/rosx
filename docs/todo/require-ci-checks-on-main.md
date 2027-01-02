---
priority: normal
date: 2027-01-01
trigger: none
---

# Require the CI checks on main

`main` has no branch protection. In the repository settings, require the test, build and bootloader jobs of `.github/workflows/ci.yml`, not `Create Release`. Only the maintainer can do this.
