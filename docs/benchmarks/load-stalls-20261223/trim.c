#include <malloc.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
static double ms(){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec*1e3+t.tv_nsec/1e6;}
int main(int c,char**v){size_t mb=atoi(v[1]),n=mb*1024*1024/512;char**p=malloc(n*sizeof*p);srand(6);
for(size_t i=0;i<n;i++){p[i]=malloc(200+rand()%600);memset(p[i],1,200);}
for(size_t i=0;i<n;i++)if(rand()%2){free(p[i]);p[i]=0;}
for(int k=0;k<4;k++){double a=ms();malloc_trim(0);printf("%zu MB heap, scattered frees: trim %d took %.1f ms\n",mb,k,ms()-a);}
for(size_t i=0;i<n;i++)if(p[i]&&i%16)free(p[i]);
for(int k=0;k<2;k++){double a=ms();malloc_trim(0);printf("  after freeing most: %.1f ms\n",ms()-a);}}
