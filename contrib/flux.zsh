# Optional OSC 7 / 133 integration for Zsh. Source after prompt setup.
[[ -o interactive && ${FLUX_SHELL_INTEGRATION-} == 1 && -z ${__flux_zsh_installed-} ]] || return 0

autoload -Uz add-zsh-hook

__flux_precmd() {
    local last_status=$?
    emulate -L zsh
    # Count bytes so percent encoding stays within the terminal's OSC limit.
    local LC_ALL=C cwd=${PWD-} encoded= char hex
    local -i i
    if [[ -n ${__flux_cmd_ran-} ]]; then
        printf '\e]133;D;%d\a' "$last_status" || return 0
    fi
    if [[ $cwd == /* && ${#cwd} -lt 1350 ]]; then
        for ((i=1; i<=${#cwd}; ++i)); do
            char=${cwd[i]}
            case $char in
                [a-zA-Z0-9._~/-]) encoded+=$char ;;
                *) printf -v hex '%%%02X' "'$char" || return 0; encoded+=$hex ;;
            esac
        done
        printf '\e]7;file://localhost%s\a' "$encoded" || return 0
    fi
    return 0
}

__flux_preexec() {
    typeset -g __flux_cmd_ran=1
    printf '\e]133;C\a' || return 0
}

add-zsh-hook precmd __flux_precmd
add-zsh-hook preexec __flux_preexec
PS1=$'%{\e]133;A\a%}'${PS1-}$'%{\e]133;B\a%}'
__flux_zsh_installed=1
