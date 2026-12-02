#import <UserNotifications/UserNotifications.h>

void og_nse_did_receive(UNNotificationRequest *request, void (^contentHandler)(UNNotificationContent *));
void og_nse_time_will_expire(void);

@interface NotificationService : UNNotificationServiceExtension
@end

@implementation NotificationService

- (void)didReceiveNotificationRequest:(UNNotificationRequest *)request withContentHandler:(void (^)(UNNotificationContent *))contentHandler {
	og_nse_did_receive(request, contentHandler);
}

- (void)serviceExtensionTimeWillExpire {
	og_nse_time_will_expire();
}

@end
