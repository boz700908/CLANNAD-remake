#import <UIKit/UIKit.h>
#include <stdint.h>
extern void clannad_native_text_result(uint64_t ticket, int status, const char *value);
@interface ClannadTextDialogHandler : NSObject <UITextFieldDelegate>
@property(nonatomic) uint64_t ticket; @property(nonatomic) NSUInteger limit; @property(nonatomic) BOOL numeric;
@property(nonatomic) BOOL finished; @property(nonatomic, weak) UIAlertController *dialog;
@end
@implementation ClannadTextDialogHandler
- (void)finish:(BOOL)accepted { if (self.finished) return; self.finished=YES; NSString *v=self.dialog.textFields.firstObject.text ?: @""; clannad_native_text_result(self.ticket,accepted?1:0,v.UTF8String); }
- (BOOL)textField:(UITextField *)field shouldChangeCharactersInRange:(NSRange)range replacementString:(NSString *)replacement {
    NSString *value=[field.text stringByReplacingCharactersInRange:range withString:replacement];
    if(value.length>self.limit)return NO;
    if(self.numeric && [replacement rangeOfCharacterFromSet:[[NSCharacterSet decimalDigitCharacterSet] invertedSet]].location!=NSNotFound)return NO;
    return YES;
}
- (BOOL)textFieldShouldReturn:(UITextField *)field { [self finish:YES]; [self.dialog dismissViewControllerAnimated:YES completion:nil]; return YES; }
@end
static UIViewController *ClannadHost(void) {
    for (UIScene *scene in UIApplication.sharedApplication.connectedScenes) {
        if (![scene isKindOfClass:UIWindowScene.class] || scene.activationState != UISceneActivationStateForegroundActive) continue;
        for (UIWindow *window in ((UIWindowScene *)scene).windows) if (window.isKeyWindow) {
            UIViewController *host=window.rootViewController; while(host.presentedViewController)host=host.presentedViewController; return host;
        }
    }
    return nil;
}
void clannad_native_text(const char *title,const char *prompt,const char *initial,const char *confirm,size_t limit,bool numeric,uint64_t ticket) {
    NSString *h=[NSString stringWithUTF8String:title]?:@""; NSString *p=[NSString stringWithUTF8String:prompt]?:@"";
    NSString *v=[NSString stringWithUTF8String:initial]?:@""; NSString *ok=[NSString stringWithUTF8String:confirm]?:@"确定";
    dispatch_async(dispatch_get_main_queue(),^{ UIViewController *host=ClannadHost(); if(!host){clannad_native_text_result(ticket,-1,NULL);return;}
        UIAlertController *dialog=[UIAlertController alertControllerWithTitle:h message:p preferredStyle:UIAlertControllerStyleAlert];
        ClannadTextDialogHandler *handler=[ClannadTextDialogHandler new]; handler.ticket=ticket;handler.limit=limit;handler.numeric=numeric;handler.dialog=dialog;
        [dialog addTextFieldWithConfigurationHandler:^(UITextField *field){field.text=v;field.placeholder=p;field.accessibilityLabel=p;field.delegate=handler;field.keyboardType=numeric?UIKeyboardTypeNumberPad:UIKeyboardTypeDefault;field.returnKeyType=UIReturnKeyDone;}];
        [dialog addAction:[UIAlertAction actionWithTitle:@"取消" style:UIAlertActionStyleCancel handler:^(UIAlertAction *a){[handler finish:NO];}]];
        [dialog addAction:[UIAlertAction actionWithTitle:ok style:UIAlertActionStyleDefault handler:^(UIAlertAction *a){[handler finish:YES];}]];
        [host presentViewController:dialog animated:YES completion:^{[dialog.textFields.firstObject becomeFirstResponder];[dialog.textFields.firstObject selectAll:nil];}];
    });
}
