// Minimal libc glue for the Blood FUSE backend. Struct layouts and syscalls
// are kept here so the Blood side only sees scalars and byte buffers.
#define _GNU_SOURCE
#include <errno.h>
#include <stdio.h>
#include <time.h>
#include <fcntl.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <unistd.h>

static char *dup_cstr(const char *p, size_t n) {
    char *s = (char *)malloc(n + 1);
    if (!s) return NULL;
    memcpy(s, p, n);
    s[n] = '\0';
    return s;
}

/// Mounts a FUSE filesystem at mountpoint using fusermount3. Returns the
/// /dev/fuse fd, or a negative value:
/// -1 socketpair/fork failed, -2 fusermount failed, -3 no fd was passed.
int graft_fuse_mount(const char *opts, size_t opts_len, const char *mnt, size_t mnt_len) {
    char *o = dup_cstr(opts, opts_len);
    char *m = dup_cstr(mnt, mnt_len);
    if (!o || !m) { free(o); free(m); return -1; }
    int sv[2];
    if (socketpair(AF_UNIX, SOCK_STREAM, 0, sv) < 0) {
        free(o); free(m);
        return -1;
    }
    pid_t pid = fork();
    if (pid < 0) {
        close(sv[0]); close(sv[1]);
        free(o); free(m);
        return -1;
    }
    if (pid == 0) {
        close(sv[0]);
        char fdstr[32];
        snprintf(fdstr, sizeof fdstr, "%d", sv[1]);
        setenv("_FUSE_COMMFD", fdstr, 1);
        execlp("fusermount3", "fusermount3", "-o", o, "--", m, (char *)NULL);
        execlp("fusermount", "fusermount", "-o", o, "--", m, (char *)NULL);
        _exit(127);
    }
    close(sv[1]);
    char buf[64];
    struct iovec iov;
    iov.iov_base = buf;
    iov.iov_len = sizeof buf;
    char cbuf[CMSG_SPACE(sizeof(int))];
    memset(cbuf, 0, sizeof cbuf);
    struct msghdr msg;
    memset(&msg, 0, sizeof msg);
    msg.msg_iov = &iov;
    msg.msg_iovlen = 1;
    msg.msg_control = cbuf;
    msg.msg_controllen = sizeof cbuf;
    int fd = -1;
    ssize_t n = recvmsg(sv[0], &msg, 0);
    if (n > 0) {
        for (struct cmsghdr *c = CMSG_FIRSTHDR(&msg); c; c = CMSG_NXTHDR(&msg, c)) {
            if (c->cmsg_level == SOL_SOCKET && c->cmsg_type == SCM_RIGHTS) {
                memcpy(&fd, CMSG_DATA(c), sizeof(int));
                break;
            }
        }
    }
    close(sv[0]);
    int status = 0;
    waitpid(pid, &status, 0);
    free(o); free(m);
    if (!WIFEXITED(status) || WEXITSTATUS(status) != 0) {
        if (fd >= 0) close(fd);
        return -2;
    }
    if (fd < 0) return -3;
    return fd;
}

/// Unmounts with fusermount3: returns 0 on success, 1 if the mount is busy,
/// 2 for any other failure. `lazy` adds -z.
int graft_fuse_unmount(const char *mnt, size_t mnt_len, int lazy) {
    char *m = dup_cstr(mnt, mnt_len);
    if (!m) return 2;
    int pipefd[2];
    if (pipe(pipefd) != 0) { free(m); return 2; }
    pid_t pid = fork();
    if (pid < 0) { free(m); close(pipefd[0]); close(pipefd[1]); return 2; }
    if (pid == 0) {
        close(pipefd[0]);
        dup2(pipefd[1], 2);
        close(pipefd[1]);
        if (lazy) execlp("fusermount3", "fusermount3", "-u", "-z", "--", m, (char *)NULL);
        else execlp("fusermount3", "fusermount3", "-u", "--", m, (char *)NULL);
        _exit(127);
    }
    close(pipefd[1]);
    char err[512];
    size_t used = 0;
    ssize_t r;
    while ((r = read(pipefd[0], err + used, sizeof(err) - 1 - used)) > 0) {
        used += (size_t)r;
        if (used >= sizeof(err) - 1) break;
    }
    err[used] = '\0';
    close(pipefd[0]);
    int status = 0;
    waitpid(pid, &status, 0);
    free(m);
    if (WIFEXITED(status) && WEXITSTATUS(status) == 0) return 0;
    if (strstr(err, "busy") != NULL) return 1;
    return 2;
}

long long graft_pread(int fd, void *buf, size_t len, long long off) {
    return (long long)pread(fd, buf, len, (off_t)off);
}

long long graft_pwrite(int fd, const void *buf, size_t len, long long off) {
    return (long long)pwrite(fd, buf, len, (off_t)off);
}

int graft_ftruncate(int fd, long long len) {
    return ftruncate(fd, (off_t)len);
}

int graft_fsync(int fd) {
    return fsync(fd);
}

int graft_open_rw(const char *path, size_t len, int create_new, int flags) {
    char *p = dup_cstr(path, len);
    if (!p) return -1;
    int oflags;
    if (create_new) oflags = O_RDWR | O_CREAT | O_EXCL;
    else if (flags == 1) oflags = O_RDWR | O_CREAT | O_TRUNC;
    else if (flags == 2) oflags = O_WRONLY | O_CREAT | O_TRUNC;
    else oflags = O_RDWR;
    int fd = open(p, oflags, 0600);
    free(p);
    return fd;
}

int graft_close(int fd) {
    return close(fd);
}

long long graft_pread_path(const char *path, size_t plen, void *buf, size_t len, long long off) {
    char *p = dup_cstr(path, plen);
    if (!p) return -1;
    int fd = open(p, O_RDONLY);
    if (fd < 0) { free(p); return -2; }
    ssize_t n = pread(fd, buf, len, (off_t)off);
    close(fd);
    free(p);
    return (long long)n;
}

long long graft_readlink(const char *path, size_t plen, char *buf, size_t len) {
    char *p = dup_cstr(path, plen);
    if (!p) return -1;
    ssize_t n = readlink(p, buf, len);
    free(p);
    return (long long)n;
}

int graft_uid(void) { return (int)getuid(); }
int graft_gid(void) { return (int)getgid(); }
long long graft_now_ms(void) {
    struct timespec ts;
    clock_gettime(CLOCK_REALTIME, &ts);
    return (long long)ts.tv_sec * 1000 + ts.tv_nsec / 1000000;
}
long long graft_file_size_path(const char *path, size_t plen) {
    char *p = dup_cstr(path, plen);
    if (!p) return -1;
    struct stat st;
    if (stat(p, &st) != 0) { free(p); return -1; }
    free(p);
    return (long long)st.st_size;
}

long long graft_self_exe(char *buf, size_t len) {
    ssize_t n = readlink("/proc/self/exe", buf, len);
    return (long long)n;
}

void graft_usleep(long long micros) {
    struct timespec ts;
    ts.tv_sec = micros / 1000000;
    ts.tv_nsec = (micros % 1000000) * 1000;
    nanosleep(&ts, NULL);
}

int graft_spawn_fuse_serve(const char *exe, size_t elen, const char *name, size_t nlen) {
    char *e = dup_cstr(exe, elen);
    char *n = dup_cstr(name, nlen);
    if (!e || !n) { free(e); free(n); return -1; }
    pid_t pid = fork();
    if (pid != 0) { free(e); free(n); return (int)pid; }
    setsid();
    int devnull = open("/dev/null", O_RDWR);
    if (devnull >= 0) {
        dup2(devnull, 0);
        dup2(devnull, 1);
        dup2(devnull, 2);
        if (devnull > 2) close(devnull);
    }
    char *argv[] = { e, "fuse", "serve", n, (char *)NULL };
    execv(e, argv);
    _exit(127);
}
