# Run by Slyne only when the user requests shell integration.
set -eu
umask 077
cd "$HOME"
mode=$1
channel=$4
first="# >>> Slyne $channel >>>"
last="# <<< Slyne $channel <<<"
if [ "$mode" = on ]; then
    cli=$(wslpath -u "$2") || exit 22
    state=$(wslpath -u "$3") || exit 22
    case "$cli$state" in *"'"*|*'
'*) exit 22;; esac
    [ -x "$cli" ] && [ -n "${WSL_INTEROP:-}" ] || exit 22
    option=
    if [ "$channel" = dev ]; then option=--dev; fi
fi

# Only select an existing login profile. Creating a new .bash_profile
# could prevent Bash from reading the user's .profile.
login=.profile
for f in .bash_profile .bash_login .profile; do
    if [ -f "$f" ]; then login=$f; break; fi
done
files=
installed=
for f in .bash_profile .bash_login .profile .bashrc .zprofile .zshrc; do
    [ -f "$f" ] || continue
    if [ "$mode" = on ]; then
        case "$f" in .bash_profile|.bash_login|.profile) [ "$f" = "$login" ] || continue;; esac
    fi
    begin=$(grep -nFx "$first" "$f" | cut -d: -f1)
    end=$(grep -nFx "$last" "$f" | cut -d: -f1)
    if [ -n "$begin$end" ]; then
        [ -n "$begin" ] && [ -n "$end" ] && [ "$end" -gt "$begin" ] || exit 21
        installed="$installed $f"
    elif [ "$mode" != on ]; then
        continue
    fi
    if [ "$mode" != status ]; then
        [ ! -L "$f" ] && [ -w "$f" ] && [ "$(stat -c %h "$f")" = 1 ] || exit 21
    fi
    files="$files $f"
done
if [ "$mode" = status ]; then printf '%s\n' "$installed"; exit; fi
if [ "$mode" = on ] && [ -z "$files" ]; then exit 20; fi

work=$(mktemp -d .slyne-shell.XXXXXXXX)
committed=no
changed=
cleanup() {
    for f in $files; do
        if [ "$committed" = no ]; then
            case " $changed " in *" $f "*) mv -- "$work/$f.orig" "$f" || continue;; esac
        fi
        rm -f -- "$work/$f.next" "$work/$f.orig"
    done
    rmdir "$work" 2>/dev/null || :
}
trap cleanup EXIT
trap 'exit 1' INT TERM HUP
for f in $files; do
    cp -p -- "$f" "$work/$f.orig"
    next="$work/$f.next"
    sed "/^$first$/,/^$last$/d" "$work/$f.orig" > "$next"
    if [ "$mode" = on ]; then
        if [ -s "$next" ] && [ -n "$(tail -c 1 "$next")" ]; then printf '\n' >> "$next"; fi
        cat >> "$next" <<BLOCK
$first
if [ -n "\${WSL_DISTRO_NAME:-}" ] && [ -r '$state' ] && [ -x '$cli' ]; then
    _slyne_port=\$('$cli' desktop $option wsl-port "\$WSL_DISTRO_NAME" </dev/null 2>/dev/null) || _slyne_port=
    case "\$_slyne_port" in
        ''|*[!0-9]*) ;;
        *)
            http_proxy="http://127.0.0.1:\$_slyne_port"
            export http_proxy https_proxy="\$http_proxy" all_proxy="\$http_proxy"
            export HTTP_PROXY="\$http_proxy" HTTPS_PROXY="\$http_proxy" ALL_PROXY="\$http_proxy"
            export no_proxy=localhost,127.0.0.1,::1 NO_PROXY=localhost,127.0.0.1,::1
        ;;
    esac
    unset _slyne_port
fi
$last
BLOCK
    fi
    chmod --reference="$f" "$next"
done
for f in $files; do
    cmp -s "$work/$f.orig" "$f" || exit 21
    if ! cmp -s "$work/$f.next" "$f"; then
        mv -- "$work/$f.next" "$f"
        changed="$changed $f"
    fi
done
committed=yes
printf '%s\n' "$files"
