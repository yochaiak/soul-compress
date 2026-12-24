# Security

## Report a problem

Please write to yochai.akoka@gmail.com. Do not open a public issue for a security problem.

Say what happens and what should happen instead. Add the output of `soul-compress --version`, your system and the exact command. A small file that shows the problem helps most. Please do not send private files.

One person maintains this program. There is no guaranteed response time.

## What is a security problem?

- An archive makes the program write to another file than the output, or write more than the limit that `--max-output` sets.
- An archive makes it read memory that does not belong to it, need far more memory than the [README](README.md#the-three-methods) says, or run without end.
- Somebody can read an archive, a restored file or an unfinished `.soul-compress-*.tmp` file who could not read its source. The README names [what the program does not copy](README.md#good-to-know).
- The program reports success, but the restored file is wrong.

For everything else, open an issue.

## What the program does not protect against

- **Changes on purpose.** The checksums (CRC-32) find accidental damage. Somebody who changes an archive can also correct its checksums. Compare a SHA-256 digest from a source that you trust.
- **Other readers.** An archive is not encrypted. Everybody who can read it can restore the file.

## Versions

Security problems are corrected in the newest release only. That is version 0.3.1, the first public one.
