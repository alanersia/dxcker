# Security Policy

## Supported versions

Security fixes are made on `main` and included in the next release. Only the
latest tagged release is supported; older releases may not receive patches.

## Reporting a vulnerability

Please do not open a public issue for a vulnerability. Use
[GitHub private vulnerability reporting](https://github.com/alanersia/dxcker/security/advisories/new)
and include:

- the affected version or commit;
- steps to reproduce and the expected impact;
- any suggested mitigation;
- whether the report contains sensitive information.

The maintainer will make a best effort to acknowledge reports within seven
days and will coordinate disclosure after a fix is available.

## Sensitive data

Docker socket access is effectively root access. Reports must not include
real credentials, container environment values, private image names, or
unedited application logs. Use minimal synthetic examples instead.
