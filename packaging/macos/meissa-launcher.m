#import <Foundation/Foundation.h>
#include <unistd.h>

int main(void) {
    @autoreleasepool {
        NSURL *command = [[NSBundle mainBundle] URLForResource:@"Meissa" withExtension:@"command"];
        if (command == nil) {
            return 1;
        }
        execl("/usr/bin/open", "open", "-a", "/System/Applications/Utilities/Terminal.app",
              command.fileSystemRepresentation, (char *)NULL);
        return 1;
    }
}
