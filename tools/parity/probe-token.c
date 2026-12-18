#include <stdio.h>

int main(int argc, char **argv) {
    if (argc >= 2) {
        FILE *f = fopen(argv[1], "rb");
        if (!f) {
            perror("open");
            return 1;
        }

        int c;
        while ((c = fgetc(f)) != EOF) {
            fputc(c, stdout);
        }

        fclose(f);
        return 0;
    }

    int c;
    while ((c = getchar()) != EOF) {
        fputc(c, stdout);
    }

    return 0;
}
