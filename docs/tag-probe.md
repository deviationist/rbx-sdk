# Tag probe

Placeholder. The read-only probe (`tools/rbx-tagprobe`, analysis in
`crates/rbx-sdk/src/tags/probe/`) measures how real files fare under a tag
rewrite, so that the rules tag writing depends on are chosen from numbers
rather than guesses. Its slice fills this page in: what it measures, how to
run it (`make tag-probe ARGS="<folder> --out <report outside it>"`), how to
read the report, and the three decisions the numbers feed (the byte-identity
rule for untouched ID3 frames, the ID3 version rule, whether an inheritable
NFSv4 ACE counts for the owner rule).

Until then the tool exits with code 30 and "not implemented in the contract
release".
