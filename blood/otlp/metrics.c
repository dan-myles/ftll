// Blood has no portable layouts for getrusage and statvfs.
#include <sys/resource.h>
#include <sys/statvfs.h>
#include <stdint.h>
void ftll_metrics(const char *dir, int64_t *cpu, int64_t *rss, int64_t *available) {
    struct rusage u;
    if (getrusage(RUSAGE_SELF,&u) == 0) {
        *cpu = (u.ru_utime.tv_sec + u.ru_stime.tv_sec) * 1000000LL +
               u.ru_utime.tv_usec + u.ru_stime.tv_usec;
        *rss = u.ru_maxrss;
#ifndef __APPLE__
        *rss *= 1024;
#endif
    }
    struct statvfs v;
    if (!statvfs(dir,&v) && v.f_frsize && v.f_bavail <= INT64_MAX/v.f_frsize)
        *available = v.f_bavail * v.f_frsize;
}
