# blockterm: runs your own .zshenv with your own ZDOTDIR, then hands back to blockterm's .zshrc.
_blockterm_dir="$ZDOTDIR"
ZDOTDIR="${BLOCKTERM_USER_ZDOTDIR:-$HOME}"
[[ -r "$ZDOTDIR/.zshenv" ]] && builtin source "$ZDOTDIR/.zshenv"
export BLOCKTERM_USER_ZDOTDIR="$ZDOTDIR"
ZDOTDIR="$_blockterm_dir"
unset _blockterm_dir
