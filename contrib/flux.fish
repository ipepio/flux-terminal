# Optional OSC 7 / 133 integration for Fish. Does not replace fish_prompt.
status is-interactive; or return 0
set -q FLUX_SHELL_INTEGRATION; and test "$FLUX_SHELL_INTEGRATION" = 1; or return 0
set -q __flux_fish_installed; and return 0
set -g __flux_fish_installed 1

function __flux_postexec --on-event fish_postexec
    set -l st $status
    printf '\e]133;D;%d\a' $st
end

function __flux_prompt --on-event fish_prompt
    if string match -q '/*' -- "$PWD"; and test (string length -- "$PWD") -lt 1350
        set -l encoded (string escape --style=url -- "$PWD" | string replace -ar '%2[fF]' '/')
        # The encoded string is ASCII; bound bytes even for multibyte PWDs.
        if test (string length -- "$encoded") -le 4047
            printf '\e]7;file://localhost%s\a' "$encoded"
        end
    end
    # This event precedes the user's prompt; leave the prompt function alone.
    printf '\e]133;A\a\e]133;B\a'
end

function __flux_preexec --on-event fish_preexec
    printf '\e]133;C\a'
end
