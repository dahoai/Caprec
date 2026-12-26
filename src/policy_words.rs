//! The words on buttons and menus that make an action wait for the owner. Pure rules for `policy.rs`.

pub fn words(label: &str) -> impl Iterator<Item = String> + '_ {
    label.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase)
}

/// Labels that usually mean an action is hard to undo or leaves the machine (sending, paying,
/// deleting, publishing), in several languages.
pub fn risky(label: &str) -> bool {
    const PHRASES: &[&str] = &["check out", "clear all", "to bin", "send money", "confirm payment", "confirmer le paiement",
        "支付", "付款", "购买", "转账", "删除", "移除", "抹掉", "发送"];
    let lower = label.to_lowercase();
    PHRASES.iter().any(|p| lower.contains(p)) || words(label).any(|word| matches!(word.as_str(),
        "delete" | "remove" | "trash" | "erase" | "send" | "submit" | "purchase" | "buy" | "pay"
        | "checkout" | "publish" | "post" | "order" | "commit" | "push" | "grant" | "revoke"
        | "approve" | "allow" | "permissions" | "permission"
        | "subscribe" | "unsubscribe" | "transfer" | "donate" | "reset"
        | "envoyer" | "envoyez" | "envoie" | "publier" | "publiez" | "payer" | "payez" | "acheter" | "achetez"
        | "commander" | "commandez" | "abonner" | "désabonner" | "virement" | "supprimer" | "supprimez" | "effacer" | "retirer"
        | "corbeille" | "approuver" | "autoriser"
        | "enviar" | "publicar" | "pagar" | "comprar" | "eliminar" | "borrar"
        | "senden" | "kaufen" | "bezahlen" | "löschen"))
}

/// Words that publish or confirm on an ordinary page. In a mail app "Reply" only opens a draft.
pub fn publishes(label: &str) -> bool {
    words(label).any(|word| matches!(word.as_str(), "reply" | "comment" | "share" | "repost" | "tweet" | "confirm"
        | "répondre" | "répondez" | "commenter" | "partager" | "partagez" | "confirmer" | "confirmez" | "valider" | "validez"
        | "responder" | "comentar" | "compartir" | "confirmar" | "antworten" | "kommentieren" | "teilen" | "bestätigen"))
}
