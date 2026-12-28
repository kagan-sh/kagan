# Sharing a plugin

Commit and push the plugin, then run `kg plugin share <path>`. It checks the plugin, refuses uncommitted changes or a commit no remote branch holds, and prints an entry that pins that commit plus a `kg plugin install git:<url>@<commit> --plugin <folder>` line (use `--plugin <folder>` to install a plugin from a subfolder of a repository). Teammates run that install line and each one approves the powers. `kg plugin update <id>` follows the ref: a commit pins it; a branch lets update follow.
