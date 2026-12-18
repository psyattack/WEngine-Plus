# Reporting a security issue

**Please report vulnerabilities privately.** Use [GitHub private reporting](https://github.com/psyattack/WEngine-Plus/security/advisories/new) or open **Security → Advisories → Report a vulnerability**. If unavailable, ask [@psyattack](https://github.com/psyattack) for a private channel. Keep sensitive details and proof-of-concept code out of public issues.

Only the latest published release receives security fixes. Check whether it still has the problem before reporting.

## What to send

- Describe who is affected, what can happen and what access is needed.
- Give minimal reproduction steps using your own test data. Include a small proof of concept if useful.
- Include WEngine-Plus and Wallpaper Engine versions, Windows build, Setup or portable, relevant settings and whether elevation was involved.
- Share only necessary [log excerpts](docs/FAQ.md#diagnostics). Remove personal paths, account names and secrets. Never attach the installed overlay, data directory, credentials, QR images or session files.

## Scope

We investigate problems in WEngine-Plus, including unauthorized local API access, unsafe file operations, privilege changes, patching, updates, installer behavior and disclosure of private data. This includes how WEngine-Plus uses external tools.

Outside scope are flaws in third-party products themselves, attacks requiring physical access or an already compromised account or administrator, and malware already running with those privileges. Steam policy consequences, content moderation, unsigned-app reputation warnings, ordinary UAC prompts and debug-only crashes without security impact are also outside scope.

## Safe harbor and response

Test only on your own machine and data. Respect other people’s accounts and systems, avoid disrupting Steam or GitHub, and allow time for a fix before disclosure. Good-faith reports following this policy will not be pursued.

The maintainer investigates acknowledged reports and publishes fixes where possible. There is no guaranteed response time or bounty. Release notes credit reporters unless they request anonymity.
