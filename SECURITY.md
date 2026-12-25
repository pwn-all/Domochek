# Security

Domochek opens doors and watches homes, so reports about its security come before everything else. It is a free open-source project that is not sold and has no paid support: the times below are what we aim for, not a contract.

## Reporting a problem

Write to **hello@pwn-all.com** with “Domochek security” in the subject, or use *Report a vulnerability* on the project's GitHub page. Please do not open a public issue. For questions about personal data: dpo@pwn-all.com.

Say what you did, what happened and which version it was (*Settings → Data*). Test only against a hub of your own.

| | |
|---|---|
| First answer | 3 working days |
| Judgement and plan | 10 working days |
| Fix for a critical or high problem | 30 days, otherwise we say why not |
| Publication | together with the fix, or 90 days after the report; we name you if you like |

Nobody who follows this and does no harm has anything to fear from us.

## Supported versions

Only the newest release gets fixes. Updating means running the installer of the new release; the data stays.

## What to know as an owner

- Create your account right after the installation: the first one owns the hub.
- Open the hub over HTTPS on every device ([two ways](docs/guide.md#https)), then switch on *Settings → Access → Only over an encrypted connection*. Until then the password crosses your Wi-Fi in the clear.
- Do not forward the hub's port to the internet. From outside, use a VPN such as WireGuard.
- Give everybody an account of their own. Administrators change the house, members use it, guards only watch the cameras, and the journal shows which recordings they have opened.
- A backup contains every password and all face data. Keep it like a key.
- Install plugins only from people you trust.

How the hub is protected, what was found in the audit of December 2026 and which risks remain: [docs/security.md](docs/security.md).
