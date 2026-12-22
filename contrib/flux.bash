# Optional OSC 7 / 133 integration for Bash. Source after prompt setup.
# Only activate where the user launched Flux with FLUX_SHELL_INTEGRATION=1.
#
# Safe under `set -u` (no unset-array expansion) and `set -e` (this element
# always exits 0 and never propagates a failing status into PROMPT_COMMAND).
[[ $- == *i* && ${FLUX_SHELL_INTEGRATION-} == 1 && -z ${__flux_prompt_installed-} ]] || return 0

__flux_prompt() {
    local status=$? LC_ALL=C path=${PWD-} encoded= char hex i
    printf '\e]133;D;%d\a' "$status" || return 0
    # Match the terminal's bounded OSC payload (percent encoding can triple bytes).
    if [[ $path == /* && ${#path} -lt 1350 ]]; then
        for ((i=0; i<${#path}; ++i)); do
            char=${path:i:1}
            case $char in
                [a-zA-Z0-9._~/-]) encoded+=$char ;;
                *) printf -v hex '%%%02X' "'$char"; encoded+=$hex ;;
            esac
        done
        printf '\e]7;file://localhost%s\a' "$encoded" || return 0
    fi
    # Never propagate an error: a failing status here would trip `set -e`
    # inside PROMPT_COMMAND even when the last command succeeded.
    return 0
}

# Append, never replace: foreign prompt programs keep running first and keep
# seeing the real `$?`. Appending to an unset variable is `set -u` safe on
# every supported bash (4.4+); `${#PROMPT_COMMAND[@]}` would not be.
#
# Only bash 5.1+ executes every element of an array PROMPT_COMMAND. On older
# shells (macOS ships 3.2) the hook is appended to the scalar with `;` so it
# actually runs while foreign prompt programs keep their order.
if (( BASH_VERSINFO[0] > 5 || (BASH_VERSINFO[0] == 5 && BASH_VERSINFO[1] >= 1) )); then
    PROMPT_COMMAND+=(__flux_prompt)
elif [[ -n ${PROMPT_COMMAND-} ]]; then
    PROMPT_COMMAND="${PROMPT_COMMAND};__flux_prompt"
else
    PROMPT_COMMAND="__flux_prompt"
fi
PS0=$'\e]133;C\a'${PS0-}
PS1=$'\\[\e]133;A\a\\]'${PS1-}$'\\[\e]133;B\a\\]'
__flux_prompt_installed=1
#
# Documented decline: because this element always exits 0, `$?` after
# PROMPT_COMMAND is 0. Environments that rely on the last command status
# surviving PROMPT_COMMAND (or that inspect `$?` inside PS1) should not
# enable the integration; this hook never replaces foreign hooks to work
# around that, it declines instead.
