#!/bin/bash
# audit.sh DATA OUT [screens] [sizes] [languages]: every screen of the app at every size, in the longest languages: what
# is cut, one over another or out of the window, a line each, and the picture of each window with something wrong (of all
# of them with SHOTS=1). The first is a regular expression ("algs|social"), the others lists ("360x640 844x390").
# DATA is a copy of an app's folder (its server a dev API's, for what comes from the network). A minute or two for everything.
cd "$(dirname "$0")/.." || exit
B=${BENCH:-target/quick/qbix-bench}
[ $# -ge 2 ] || { sed -n '2,5s/^# //p' "$0"; exit 1; }
export B D=$1 O=$2 SHOTS
F=${3:-.}
SIZES=${4:-360x640 392x844 412x915 844x390 800x1280 1100x700 1440x900 2000x1203}
LANGS=${5:-en fr de}
mkdir -p "$O"

# A screen a line: its name, what opens it (a variable of the app's, a preference as "key=value"), what is pressed
# there. "p:" before a step is for a phone's layout alone, "d:" for a wide one.
screens() { cat <<'END'
timer|
timer-comp|timer.tab=comp
timer-session|QBIX_STATE=session
timer-solves|QBIX_STATE=solves
timer-solve|QBIX_STATE=session QBIX_SECTION=profile QBIX_SOLVE=1
timer-sessions|QBIX_STATE=sessions
timer-cross|QBIX_STATE=cross
timer-pick|QBIX_STATE=menu
timer-entry||tap @PENCIL
timer-options||tap @SLIDERS
menu||p:tap @ELLIPSIS
palette|QBIX_PALETTE=pll
training-daily|QBIX_SECTION=training training.kind=daily
training-modules|QBIX_SECTION=training training.kind=modules
training-cases|QBIX_SECTION=training training.kind=cases
training-steps|QBIX_SECTION=training training.kind=steps
training-recognition|QBIX_SECTION=training training.kind=recognition
training-review|QBIX_SECTION=training training.kind=review
training-blind|QBIX_SECTION=training training.kind=blind
training-pages|QBIX_SECTION=training training.kind=daily|p:tap @CHEVRON_UP
training-edit|QBIX_SECTION=training QBIX_EDIT=ready:pll
training-pane-daily|QBIX_SECTION=training training.kind=daily QBIX_PANE=daily
training-pane-choose|QBIX_SECTION=training training.kind=cases QBIX_PANE=choose
training-pane-cases|QBIX_SECTION=training training.kind=cases QBIX_PANE=cases
training-setup-0|QBIX_SECTION=training QBIX_SETUP=0
training-setup-1|QBIX_SECTION=training QBIX_SETUP=1
training-setup-2|QBIX_SECTION=training QBIX_SETUP=2
training-run-module|QBIX_SECTION=training QBIX_MODULE=ready:pll
training-run-cases|QBIX_SECTION=training training.kind=cases QBIX_ZEN=1
training-run-steps|QBIX_SECTION=training training.kind=steps QBIX_ZEN=1
training-run-recognition|QBIX_SECTION=training training.kind=recognition QBIX_ZEN=1
training-missed|QBIX_SECTION=training training.kind=recognition QBIX_ZEN=1|key space; wait 0.5; tap Missed; wait 0.3; tap @CLOSE
training-catch-up|QBIX_SECTION=training training.kind=recognition QBIX_ZEN=1|key space; wait 0.5; tap Missed; wait 0.3; tap @CLOSE; tap Train them
training-run-blind|QBIX_SECTION=training training.kind=blind QBIX_ZEN=1
training-end-recognition|QBIX_SECTION=training training.kind=recognition QBIX_RECAP=1
training-end-day|QBIX_SECTION=training training.kind=daily QBIX_RECAP=1
algs-0|QBIX_SECTION=algs algs.step.cfop=0
algs-1|QBIX_SECTION=algs algs.step.cfop=1
algs-2|QBIX_SECTION=algs algs.step.cfop=2
algs-3|QBIX_SECTION=algs algs.step.cfop=3
algs-case|QBIX_SECTION=algs QBIX_CASE=OLL_27
algs-puzzle|QBIX_SECTION=algs algs.puzzle=sq1
algs-lessons|QBIX_SECTION=algs algs.method.333=beginner algs.step.beginner=2
algs-lessons-many|QBIX_SECTION=algs algs.method.333=beginner algs.step.beginner=4
algs-lessons-none|QBIX_SECTION=algs algs.puzzle=clock algs.step.beginner=2
algs-lesson|QBIX_SECTION=algs algs.method.333=beginner algs.step.beginner=2|tap Right insertion; wait 1
challenges-duel|QBIX_SECTION=challenges challenges.tab=duel|net 3
challenges-daily|QBIX_SECTION=challenges challenges.tab=daily|net 3
challenges-tournaments|QBIX_SECTION=challenges challenges.tab=tournaments|net 3
wca-rankings|QBIX_SECTION=challenges challenges.tab=wca wca.tab=rankings|net 3
wca-records|QBIX_SECTION=challenges challenges.tab=wca wca.tab=records|net 3
wca-competitions|QBIX_SECTION=challenges challenges.tab=wca wca.tab=competitions|net 3
wca-people|QBIX_SECTION=challenges challenges.tab=wca wca.tab=people|net 3
wca-region|QBIX_SECTION=challenges challenges.tab=wca wca.tab=rankings|net 3; tap @GLOBE
social-messages|QBIX_SECTION=social social.tab=messages|net 3
social-friends|QBIX_SECTION=social social.tab=friends|net 3
social-groups|QBIX_SECTION=social social.tab=groups|net 3
social-coaching|QBIX_SECTION=social social.tab=coaching|net 3
profile-overview|QBIX_SECTION=profile profile.tab=overview
profile-statistics|QBIX_SECTION=profile profile.tab=statistics
profile-distribution|QBIX_SECTION=profile profile.tab=statistics profile.chart=distribution
profile-sessions|QBIX_SECTION=profile profile.tab=statistics|p:seek 180,300 @LAYERS; p:tap @LAYERS
profile-solves|QBIX_SECTION=profile profile.tab=statistics|p:seek 180,300 @LIST; p:tap @LIST
profile-training|QBIX_SECTION=profile profile.tab=training
profile-awards|QBIX_SECTION=profile profile.tab=awards
profile-award|QBIX_SECTION=profile profile.tab=awards|tap @STAR
profile-battles|QBIX_SECTION=profile profile.tab=battles|net 3
profile-analysis|QBIX_SECTION=profile profile.tab=analysis
year-0|QBIX_SECTION=profile QBIX_YEAR=0
year-1|QBIX_SECTION=profile QBIX_YEAR=1
year-2|QBIX_SECTION=profile QBIX_YEAR=2
year-3|QBIX_SECTION=profile QBIX_YEAR=3
year-4|QBIX_SECTION=profile QBIX_YEAR=4
year-5|QBIX_SECTION=profile QBIX_YEAR=5
year-6|QBIX_SECTION=profile QBIX_YEAR=6
year-7|QBIX_SECTION=profile QBIX_YEAR=7
settings|QBIX_SECTION=settings
settings-end|QBIX_SECTION=settings|p:wheel 180,400 -3000; d:wheel 200,250 -900
settings-delete|QBIX_SECTION=settings|p:seek 180,300 Delete; d:seek 600,200 Delete; tap Delete
help|QBIX_SECTION=help
help-search|QBIX_SECTION=help QBIX_QUERY=pll
help-guide|QBIX_SECTION=help|seek 200,200 Messages and tournaments; tap Messages and tournaments
help-notation|QBIX_SECTION=help|seek 200,200 Notation; tap Notation
devices|QBIX_SECTION=devices QBIX_RADIO=demo
devices-off|QBIX_SECTION=devices QBIX_RADIO=off|net 1
devices-found|QBIX_SECTION=devices QBIX_RADIO=demo|seek 200,200 Search for cubes; tap Search for cubes; net 1
devices-id|QBIX_SECTION=devices QBIX_RADIO=demo|seek 200,200 Search for cubes; tap Search for cubes; net 1; seek 200,300 2:Connect; tap 2:Connect; net 1
devices-connected|QBIX_SECTION=devices QBIX_RADIO=demo|seek 200,200 Search for cubes; tap Search for cubes; net 1; tap Connect; net 1
devices-lost|QBIX_SECTION=devices QBIX_RADIO=lost|seek 200,200 Search for cubes; tap Search for cubes; net 1; tap Connect; net 1
END
}

# What is written in 10 points is so on purpose (the country codes); under 11 otherwise, a text had to shrink.
one() {
  IFS='|' read -r size lang name set steps <<<"$1"
  w=${size%x*} n=$size-$lang-$name o=() s="settle"
  # A phone or a tablet, lying down too, is touched and has the system's bars.
  case $size in 844x390|800x1280|??0x*|3??x*|4??x*) o+=(--android) ;; esac
  for x in $set; do case $x in QBIX_*) o+=(--env "${x//_2/ 2}") ;; *) o+=(--pref "$x") ;; esac; done
  IFS=';' read -ra all <<<"$steps"
  for x in "${all[@]}"; do
    x=${x# }
    case $x in p:*) [ "$w" -lt 720 ] && s+="; ${x#p:}; settle" ;; d:*) [ "$w" -ge 720 ] && s+="; ${x#d:}; settle" ;; *) s+="; $x; settle" ;; esac
  done
  [ -n "$SHOTS" ] && s+="; shot $n"
  timeout 60 "$B" --data "$D" --size "$size" --scale 1 "${o[@]}" --lang "$lang" --out "$O" "$s; check $n" </dev/null 2>&1 | grep -v "^app opened\|^shot \| 10\.0  .*⚠ very small$" | sed "/$n: /!s/^/$n: ⚠ /" | cut -c1-260
}
export -f one
for size in $SIZES; do for lang in $LANGS; do screens | grep -E "^($F)[^|]*\|" | sed "s/^/$size|$lang|/"; done; done | tr '\n' '\0' | xargs -0 -P $(($(nproc) * 2)) -I{} bash -c 'one "$1"' _ {} | sort -t- -k3 | tee "$O/audit.txt"
