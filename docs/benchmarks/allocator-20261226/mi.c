// Preloaded: what glibc's allocator holds, every 10 s, to $MI_OUT.
#include <malloc.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>
static void *run(void *p) {
  FILE *f = p;
  for (int t = 0;; t += 10) {
    struct mallinfo2 m = mallinfo2();
    fprintf(f, "{\"t\":%d,\"used\":%.1f,\"free\":%.1f,\"mapped\":%.1f,\"arena\":%.1f}\n", t,
            m.uordblks / 1e6, m.fordblks / 1e6, m.hblkhd / 1e6, m.arena / 1e6);
    fflush(f);
    sleep(10);
  }
}
__attribute__((constructor)) static void start(void) {
  const char *n = getenv("MI_OUT");
  FILE *f = n ? fopen(n, "w") : NULL;
  pthread_t t;
  if (f) pthread_create(&t, NULL, run, f);
}
