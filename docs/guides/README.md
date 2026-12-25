# Guides

How to do a task, step by step. What a command accepts and what always holds is in the documents each guide links.

## Using rdm

| Guide | What it is for |
|---|---|
| [Bootstrap and init](bootstrap-init.md) | Setting up a plan repo and its configuration |
| [Running the server](running-the-server.md) | Running `rdm serve` for yourself or for others |
| [Claude Code web sandbox](claude-code-web.md) | Using a plan repo from a Claude Code web session |
| [Starting agents](agent-sessions.md) | Starting coding agents from tmux, a script or an editor, and going back to them |
| [Codex setup](codex-support.md) | Installing the Codex skills, and what they can do |
| [Using rdm with pi](pi-support.md) | Installing rdm for pi, connecting Claude, and doing a phase or a task |
| [Working through a roadmap with pi](pi-roadmap.md) | Having pi do phase after phase, also while nobody watches, and going on after a stop |
| [Running pi in a container](pi-in-a-container.md) | Limiting what pi's commands can reach when nobody watches |
| [Emacs package](emacs.md) | Installing and using the Emacs package |

## Working on rdm

| Guide | What it is for |
|---|---|
| [Changing the lane](changing-the-lane.md) | Which copy of a skill or script runs here, what is generated from what, and how to try a change |
| [Dev harnesses](dev-harnesses.md) | Test suites with special needs, and accepting a change in CLI output |
| [SlopCodeBench](scbench-benchmark.md) | Running the maintainability benchmark |
| [Benchmarking the refuter](refuter-benchmark.md) | Comparing two settings of the refuter on findings from past reviews |
| [Comparing refuter models](refuter-corpus.md) | Comparing models on findings a person checked, and adding to them |
| [Fitting the estimator's formula](refit-estimator.md) | Fitting a formula on your plan history, over the scores of a model on your own machine |
| [Judging a formula](judge-a-formula.md) | Choosing the model that gives the scores, and deciding on the held-out set whether a fitted formula is adopted |

Four are older than the limit of 1,000 words in [`DOC-2`](../standards/documentation.md#doc-2--a-document-has-at-most-1000-words) and exceed it: the server, the web sandbox, the Emacs package and SlopCodeBench.
