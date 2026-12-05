# blockterm: loads your own zsh setup, then reports where each command and its output start and
# end (OSC 133) and the working directory (OSC 7). blockterm draws its own prompt, so zsh's is
# reduced to the invisible "prompt ends" marker.
ZDOTDIR="$BLOCKTERM_USER_ZDOTDIR"
[[ -r "$ZDOTDIR/.zshrc" ]] && builtin source "$ZDOTDIR/.zshrc"

autoload -Uz add-zsh-hook
(( $+functions[prompt] )) && prompt off 2>/dev/null
unsetopt prompt_sp prompt_cr 2>/dev/null

_blockterm_precmd() {
  local code=$?
  if [[ -n $_blockterm_running ]]; then
    builtin printf '\e]133;D;%s\a' "$code"
    _blockterm_running=
  fi
  local dir=${PWD//\%/%25}
  builtin printf '\e]7;file://%s%s\a' "${HOST}" "${dir// /%20}"
  builtin printf '\e]133;A\a'
}

_blockterm_preexec() {
  _blockterm_running=1
  builtin printf '\e]133;C\a'
}

# Our precmd first (it needs $? untouched), our preexec last (right before the command runs).
precmd_functions=(_blockterm_precmd ${precmd_functions:#_blockterm_precmd})
preexec_functions=(${preexec_functions:#_blockterm_preexec} _blockterm_preexec)

PS1=$'%{\e]133;B\a%}'
PS2=''
RPROMPT=''
RPS1=''

# Every command name zsh knows, so blockterm can colour known and unknown commands.
if [[ -n $BLOCKTERM_INFO_FILE ]]; then
  zmodload zsh/parameter 2>/dev/null
  {
    builtin print -rl -- "name "${^${(k)aliases}} "name "${^${(k)functions}} "name "${^${(k)builtins}} \
      "name "${^${(k)reswords}} "name "${^${(k)commands}}
  } >| "$BLOCKTERM_INFO_FILE"
fi
