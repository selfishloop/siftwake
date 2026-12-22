cd ~; until grep -q EXPDONE exp.log; do sleep 2; done
sum() { awk '/^([0-9]+ )?(pwrite64|write|pwritev|writev)\(/ && match($0,/<[^>]*>/){p=substr($0,RSTART+1,RLENGTH-2); sub(/.*\//,"",p); gsub(/[0-9a-f]*[0-9][0-9a-f]*/,"N",p); gsub(/run-[0-9a-fN]+/,"run",p); if($0 ~ /= [0-9]+$/){b[p]+=$NF; c[p]++; t+=$NF}} END{for(p in b) printf "%8.1f MB %5.1f%% %7d %s\n",b[p]/1e6,100*b[p]/t,c[p],p; printf "%8.1f MB toplam\n",t/1e6}' $1 | sort -rn | head -16; }
w() { strace -f --seccomp-bpf -y -e trace=write,pwrite64,writev,pwritev -s 0 -o st$1 ./E load w$1 siftwake $2 1000 $3 > w$1.json 2> w$1.err; echo "== $2 belge, commit $3"; grep -o '"[a-z_]*mb":[0-9.]*' w$1.json | tr '\n' ' '; echo; sum st$1; }
w 1 300000 1000 > o1 & w 2 100000 100 > o2 & wait; cat o1 o2 > w2.log; echo DONE >> w2.log
