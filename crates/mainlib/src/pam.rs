//! Checks a password with PAM, the login system every Linux distribution uses.
//! This is the only file with unsafe code.
#![allow(unsafe_code)]

use std::{
    ffi::{CStr, CString, c_char, c_int, c_uint, c_void},
    ptr,
};

const SUCCESS: c_int = 0;
const BUF_ERR: c_int = 5;
const CONV_ERR: c_int = 19;
const PROMPT_ECHO_OFF: c_int = 1;
const PROMPT_ECHO_ON: c_int = 2;
const ITEM_USER: c_int = 2;
const ITEM_RHOST: c_int = 4;
const ITEM_FAIL_DELAY: c_int = 10;
const SILENT: c_int = 0x8000;
const DISALLOW_NULL_AUTHTOK: c_int = 1;

#[repr(C)]
struct Message {
    style: c_int,
    text: *const c_char,
}

#[repr(C)]
struct Response {
    text: *mut c_char,
    code: c_int,
}

#[repr(C)]
struct Conversation {
    ask: extern "C" fn(c_int, *const *const Message, *mut *mut Response, *mut c_void) -> c_int,
    data: *mut c_void,
}

#[link(name = "pam")]
unsafe extern "C" {
    fn pam_start(
        service: *const c_char,
        user: *const c_char,
        conversation: *const Conversation,
        handle: *mut *mut c_void,
    ) -> c_int;
    fn pam_end(handle: *mut c_void, status: c_int) -> c_int;
    fn pam_authenticate(handle: *mut c_void, flags: c_int) -> c_int;
    fn pam_acct_mgmt(handle: *mut c_void, flags: c_int) -> c_int;
    fn pam_set_item(handle: *mut c_void, item: c_int, value: *const c_void) -> c_int;
    fn pam_get_item(handle: *const c_void, item: c_int, value: *mut *const c_void) -> c_int;
}

unsafe extern "C" {
    fn calloc(count: usize, size: usize) -> *mut c_void;
    fn free(pointer: *mut c_void);
    fn strdup(text: *const c_char) -> *mut c_char;
}

struct Answers {
    password: CString,
    used: bool,
}

/// Answers PAM's one password prompt. A second question, such as a one-time code, ends the try.
extern "C" fn answer(
    count: c_int,
    messages: *const *const Message,
    responses: *mut *mut Response,
    data: *mut c_void,
) -> c_int {
    let Ok(count) = usize::try_from(count) else {
        return CONV_ERR;
    };
    if count == 0 || count > 32 || messages.is_null() || responses.is_null() || data.is_null() {
        return CONV_ERR;
    }
    // SAFETY: PAM passes `count` valid messages, and `data` is the `Answers` given to pam_start,
    // which outlives the handle. PAM frees the responses, so they come from the C allocator.
    unsafe {
        let answers = &mut *data.cast::<Answers>();
        let list = calloc(count, size_of::<Response>()).cast::<Response>();
        if list.is_null() {
            return BUF_ERR;
        }
        let mut result = SUCCESS;
        for i in 0..count {
            let message = *messages.add(i);
            match (*message).style {
                PROMPT_ECHO_OFF if !answers.used => {
                    answers.used = true;
                    (*list.add(i)).text = strdup(answers.password.as_ptr());
                }
                PROMPT_ECHO_OFF | PROMPT_ECHO_ON => result = CONV_ERR,
                _ => {}
            }
        }
        if result != SUCCESS {
            for i in 0..count {
                free((*list.add(i)).text.cast());
            }
            free(list.cast());
            return result;
        }
        *responses = list;
    }
    SUCCESS
}

/// Stops PAM adding its own wait after a wrong password. The helper adds an even one itself.
extern "C" fn no_delay(_status: c_int, _micros: c_uint, _data: *mut c_void) {}

/// Checks the password and that the account may be used now. Returns PAM's name for the user.
pub fn check(
    service: &str,
    user: &str,
    password: &str,
    from: &str,
) -> Result<String, &'static str> {
    const WRONG: &str = "wrong name or password";
    let c = |text: &str| CString::new(text).map_err(|_| WRONG);
    let (service, user, from) = (c(service)?, c(user)?, c(from)?);
    let mut answers = Answers {
        password: c(password)?,
        used: false,
    };
    let conversation = Conversation {
        ask: answer,
        data: ptr::from_mut(&mut answers).cast(),
    };
    let mut handle = ptr::null_mut();
    // SAFETY: every pointer stays valid until pam_end, and the handle is only used after
    // pam_start succeeded. The fail-delay item is a function pointer by PAM's definition.
    unsafe {
        if pam_start(service.as_ptr(), user.as_ptr(), &conversation, &mut handle) != SUCCESS {
            return Err("PAM did not start");
        }
        pam_set_item(handle, ITEM_FAIL_DELAY, no_delay as *const c_void);
        pam_set_item(handle, ITEM_RHOST, from.as_ptr().cast());
        let flags = SILENT | DISALLOW_NULL_AUTHTOK;
        let mut status = pam_authenticate(handle, flags);
        let mut result = Err(WRONG);
        if status == SUCCESS {
            status = pam_acct_mgmt(handle, flags);
            result = Err("account locked or expired, or its password must be changed");
        }
        if status == SUCCESS {
            let mut name = ptr::null();
            status = pam_get_item(handle, ITEM_USER, &mut name);
            result = Err("PAM gave no user name");
            if status == SUCCESS && !name.is_null() {
                let name = CStr::from_ptr(name.cast()).to_str();
                result = name.map(str::to_string).map_err(|_| WRONG);
            }
        }
        pam_end(handle, status);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Asks the way PAM does. Returns the status and the texts that came back.
    fn ask(styles: &[c_int], answers: &mut Answers) -> (c_int, Vec<Option<String>>) {
        let messages: Vec<_> = styles
            .iter()
            .map(|&style| Message {
                style,
                text: c"Password: ".as_ptr(),
            })
            .collect();
        let pointers: Vec<_> = messages.iter().map(ptr::from_ref).collect();
        let mut responses = ptr::null_mut();
        let data = ptr::from_mut(answers).cast();
        let count = styles.len() as c_int;
        let status = answer(count, pointers.as_ptr(), &mut responses, data);
        if responses.is_null() {
            return (status, vec![]);
        }
        // SAFETY: `answer` made one response for each message, with the C allocator.
        let texts = unsafe {
            let texts = (0..styles.len()).map(|i| {
                let text = (*responses.add(i)).text;
                let copy = (!text.is_null()).then(|| CStr::from_ptr(text).to_str().unwrap().into());
                free(text.cast());
                copy
            });
            let texts = texts.collect();
            free(responses.cast());
            texts
        };
        (status, texts)
    }

    fn answers() -> Answers {
        Answers {
            password: c"secret".into(),
            used: false,
        }
    }

    #[test]
    fn the_password_answers_one_question_only() {
        const INFO: c_int = 4;
        let mut one = answers();
        let (status, texts) = ask(&[INFO, PROMPT_ECHO_OFF], &mut one);
        assert_eq!(status, SUCCESS);
        assert_eq!(texts, [None, Some("secret".into())]);
        assert_eq!(ask(&[PROMPT_ECHO_OFF], &mut one), (CONV_ERR, vec![]));
        let two = ask(&[PROMPT_ECHO_OFF, PROMPT_ECHO_OFF], &mut answers());
        assert_eq!(two, (CONV_ERR, vec![]));
        let visible = ask(&[PROMPT_ECHO_ON], &mut answers());
        assert_eq!(visible, (CONV_ERR, vec![]));
    }

    #[test]
    fn odd_questions_are_refused() {
        assert_eq!(ask(&[], &mut answers()).0, CONV_ERR);
        assert_eq!(ask(&[4; 32], &mut answers()).0, SUCCESS);
        assert_eq!(ask(&[4; 33], &mut answers()).0, CONV_ERR);
        let mut list = ptr::null_mut();
        let message = ptr::null();
        let none = answer(1, &message, &mut list, ptr::null_mut());
        assert_eq!(none, CONV_ERR);
        let data = ptr::from_mut(&mut answers()).cast();
        assert_eq!(answer(1, ptr::null(), &mut list, data), CONV_ERR);
        assert_eq!(answer(-1, &message, &mut list, data), CONV_ERR);
        assert_eq!(answer(1, &message, ptr::null_mut(), data), CONV_ERR);
    }

    #[test]
    fn a_user_who_does_not_exist_is_refused() {
        let result = check("mainlib-test", "mainlib-nobody", "x", "::1");
        assert_eq!(result, Err("wrong name or password"));
        assert!(check("mainlib-test", "a\0b", "x", "::1").is_err());
    }
}
