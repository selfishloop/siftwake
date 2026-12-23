cd ~/t
sum() { awk '/^([0-9]+ )?(pwrite64|write|pwritev|writev)\(/ && match($0,/<[^>]*>/){p=substr($0,RSTART+1,RLENGTH-2); sub(/.*\//,"",p); gsub(/[0-9a-f]*[0-9][0-9a-f]*/,"N",p); gsub(/run-[0-9a-fN]+/,"run",p); if($0 ~ /= [0-9]+$/){b[p]+=$NF; c[p]++; t+=$NF}} END{for(p in b) printf "%8.1f MB %5.1f%% %7d %s\n",b[p]/1e6,100*b[p]/t,c[p],p; printf "%8.1f MB toplam\n",t/1e6}' $1 | sort -rn | head -11; }
w() { strace -f --seccomp-bpf -y -e trace=write,pwrite64,writev,pwritev -s 0 -o st-$1-$2 ./$1-target/release/siftwake-validation load w-$1-$2 siftwake $2 1000 $3 > w-$1-$2.json 2> w-$1-$2.err; echo "== $1: $2 belge, commit $3"; sum st-$1-$2; rm -r st-$1-$2 w-$1-$2; }
for v in old new; do for a in "300000 1000" "100000 100"; do set -- $a; w $v $1 $2 > o-$v-$1 & done; done; wait
cat o-old-300000 o-new-300000 o-old-100000 o-new-100000 > written.txt
