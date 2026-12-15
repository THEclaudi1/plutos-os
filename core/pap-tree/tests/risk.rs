//! Plutos's own reading of a named action's risk (Task 17), shared by
//! agentd's judgment and the helper's check before it asks the app.

use pap_tree::{Risk, plutos_risk};

#[test]
fn the_highest_word_wins_and_none_is_read() {
    assert_eq!(plutos_risk("notes.new", "New note", "New"), Risk::Read);
    assert_eq!(plutos_risk("mail.send", "Save", ""), Risk::Send);
    assert_eq!(plutos_risk("press", "", "Remove row"), Risk::Delete);
    assert_eq!(plutos_risk("press", "Pay and send", ""), Risk::Spend);
    assert_eq!(plutos_risk("shop.place_order", "", ""), Risk::Spend);
    assert_eq!(
        plutos_risk("press", "", "Sender"),
        Risk::Read,
        "whole words"
    );
    assert_eq!(plutos_risk("press", "", "SEND"), Risk::Send, "any case");
}

#[test]
fn camel_case_ids_are_split_into_words() {
    assert_eq!(plutos_risk("mail.sendNow", "", ""), Risk::Send);
    assert_eq!(plutos_risk("cart.placeOrder", "", ""), Risk::Spend);
    assert_eq!(plutos_risk("HTTPSend", "", ""), Risk::Send);
    assert_eq!(plutos_risk("files.trashAll", "", ""), Risk::Delete);
    assert_eq!(
        plutos_risk("doc.resend2", "", ""),
        Risk::Read,
        "resend isn't send"
    );
    assert_eq!(plutos_risk("SenderList", "", ""), Risk::Read);
}

#[test]
fn replying_forwarding_sharing_uploading_and_inviting_send() {
    for w in [
        "mail.reply",
        "mail.forward",
        "doc.shareLink",
        "files.upload",
        "class.invite",
    ] {
        assert_eq!(plutos_risk(w, "", ""), Risk::Send, "{w}");
    }
    assert_eq!(plutos_risk("press", "", "Reply all"), Risk::Send);
}

#[test]
fn risk_is_written_in_small_words() {
    assert_eq!(serde_json::to_string(&Risk::Send).unwrap(), "\"send\"");
    let r: Risk = serde_json::from_str("\"spend\"").unwrap();
    assert_eq!(r, Risk::Spend);
}
