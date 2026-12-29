// Blood's Stat omits st_uid. Check ownership and type on the same lstat result.
#include <sys/stat.h>
#include <unistd.h>
int ftll_private_path(const char *path, int directory) {
    struct stat s;
    return lstat(path, &s) == 0 && s.st_uid == geteuid() && !(s.st_mode & 077)
        && (directory ? S_ISDIR(s.st_mode) : S_ISREG(s.st_mode));
}
