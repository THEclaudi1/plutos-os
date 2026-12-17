//! The risky words in languages other than English, for both readings of a
//! button: `plutos_risk` (named actions) and the screenshot loop's clicks
//! (pikko-agent's `rules.rs`). English stays with each of them.
//!
//! Plutos's own interface is in English only, but the apps it uses aren't.
//! These are the languages most web pages are written in after English, and
//! the ones most people speak: Arabic, Bengali, Chinese (both scripts),
//! Czech, Dutch, French, German, Hindi, Indonesian and Malay, Italian,
//! Japanese, Korean, Persian, Polish, Portuguese, Russian, Spanish, Thai,
//! Turkish, Ukrainian and Vietnamese.
//!
//! The words are the ones browsers put on such buttons (the translations in
//! Microsoft Edge, Opera and Vivaldi), in the forms buttons use, with the
//! usual shop and bank words added. A word too many costs a question; a
//! missing one can send something.

/// One language's words: that spend, delete, and send or make public.
/// Words are apart by `|`; a phrase's own words by a space.
pub(crate) type Words = [&'static str; 3];

/// Languages that put spaces between words: matched as whole words.
pub(crate) const SPACED: &[(&str, Words)] = &[
    (
        "ar",
        [
            "شراء|الشراء|اشتر|اشتري|دفع|الدفع|ادفع|سداد|اطلب|طلب|تحويل",
            "حذف|الحذف|احذف|إزالة|ازالة|مسح|محو|إلغاء التثبيت|تهيئة",
            "إرسال|ارسال|أرسل|ارسل|نشر|انشر|تأكيد|قبول|أوافق|موافق|موافقة|رد|الرد|إعادة توجيه|مشاركة|رفع|دعوة",
        ],
    ),
    (
        "bn",
        [
            "কিনুন|কেনা|পেমেন্ট|পে করুন|পরিশোধ|অর্ডার|ট্রান্সফার",
            "মুছুন|মুছে|অপসারণ|সরান|আনইনস্টল|ডিলিট|ফরম্যাট|পরিত্যাগ",
            "পাঠান|পোস্ট|প্রকাশ|নিশ্চিত|জমা|স্বীকার|গ্রহণ|সম্মত|উত্তর|ফরওয়ার্ড|শেয়ার|আপলোড|আমন্ত্রণ",
        ],
    ),
    (
        "cs",
        [
            "koupit|zaplatit|objednat|převést",
            "odstranit|smazat|odebrat|vymazat|odinstalovat|zahodit|formátovat|naformátovat",
            "odeslat|poslat|publikovat|zveřejnit|potvrdit|přijmout|souhlasím|odpovědět|přeposlat|sdílet|nahrát|pozvat",
        ],
    ),
    (
        "de",
        [
            "kaufen|bezahlen|zahlen|bestellen|überweisen|zur kasse",
            "löschen|entfernen|deinstallieren|formatieren|verwerfen",
            "senden|absenden|versenden|veröffentlichen|posten|bestätigen|akzeptieren|annehmen|zustimmen|stimme zu|einreichen|antworten|weiterleiten|teilen|hochladen|einladen",
        ],
    ),
    (
        "es",
        [
            "comprar|compra|pagar|paga|pedir|pedido|transferir|transferencia",
            "eliminar|elimina|borrar|borra|suprimir|quitar|desinstalar|descartar|formatear|vaciar",
            "enviar|envía|publicar|publica|confirmar|confirma|aceptar|acepto|reenviar|compartir|subir|invitar",
        ],
    ),
    (
        "fa",
        [
            "خرید|خریداری|پرداخت|سفارش|انتقال",
            "حذف|پاک کردن|پاک کنید|برداشتن|لغو نصب|فرمت",
            "ارسال|انتشار|تأیید|تایید|پذیرش|می پذیرم|موافقم|پاسخ|اشتراک گذاری|هم رسانی|بارگذاری|آپلود|دعوت",
        ],
    ),
    (
        "fr",
        [
            "acheter|achat|payer maintenant|payer par|payer avec|payer la|payer ma|commande|transférer|virement",
            "supprimer|effacer|désinstaller|formater",
            "envoyer|publier|confirmer|valider|accepte|soumettre|répondre|partager|téléverser",
        ],
    ),
    (
        "hi",
        [
            "खरीदें|ख़रीदें|खरीदना|भुगतान|पेमेंट|चुकाएं|चुकाएँ|ऑर्डर|ट्रांसफर|ट्रांसफ़र",
            "मिटाएं|मिटाएँ|हटाएं|हटाएँ|निकालें|डिलीट|अनइंस्टॉल|स्थापना रद्द|फ़ॉर्मैट|फ़ॉर्मेट|खारिज",
            "भेजें|पोस्ट|प्रकाशित|पुष्टि|सबमिट|स्वीकार|सहमत|जवाब|उत्तर|अग्रेषित|साझा|शेयर|अपलोड|आमंत्रित",
        ],
    ),
    // Indonesian and Malay.
    (
        "id",
        [
            "beli|bayar|pesan|pesanan|pindahkan dana",
            "hapus|buang|padam|copot|alih keluar|nyahpasang",
            "kirim|hantar|terbitkan|publikasikan|siarkan|konfirmasi|konfirmasikan|sahkan|sah|terima|setuju|ajukan|balas|teruskan|bagikan|berbagi|kongsi|kongsikan|unggah|undang|jemput",
        ],
    ),
    (
        "it",
        [
            "acquista|acquistare|acquisto|compra|comprare|paga|pagare|ordina|trasferisci|bonifico",
            "elimina|eliminare|cancella|cancellare|rimuovi|rimuovere|disinstalla|formatta|scarta",
            "invia|inviare|pubblica|pubblicare|conferma|confermare|accetta|accettare|accetto|rispondi|inoltra|condividi|invita",
        ],
    ),
    (
        "nl",
        [
            "kopen|koop|betalen|betaal|bestellen|bestel|overmaken|overboeken|afrekenen",
            "verwijderen|verwijder|wissen|formatteren|weggooien",
            "verzenden|verstuur|versturen|stuur|sturen|publiceren|plaatsen|bevestigen|bevestig|accepteren|akkoord|indienen|beantwoorden|doorsturen|delen|uploaden|uitnodigen",
        ],
    ),
    (
        "pl",
        [
            "kup|kupuję|kupić|zapłać|płacę|zamów|zamawiam|przelej|przelew",
            "usuń|usunąć|skasuj|wymaż|odinstaluj|odrzuć|formatuj|sformatuj",
            "wyślij|opublikuj|publikuj|potwierdź|akceptuj|akceptuję|zaakceptuj|zgadzam się|prześlij|przekaż|odpowiedz|udostępnij|zaproś",
        ],
    ),
    (
        "pt",
        [
            "comprar|compra|pagar|pedido|encomendar|transferir|transferência",
            "excluir|apagar|eliminar|desinstalar|descartar|formatar",
            "enviar|publicar|postar|confirmar|aceitar|aceito|concordo|concordar|encaminhar|compartilhar|partilhar|convidar",
        ],
    ),
    (
        "ru",
        [
            "купить|оплатить|заплатить|заказать|оформить|перевести|перевод",
            "удалить|стереть|форматировать|отформатировать",
            "отправить|опубликовать|подтвердить|принять|принимаю|согласен|согласна|ответить|переслать|поделиться|пригласить|выгрузить",
        ],
    ),
    (
        "tr",
        [
            "satın al|öde|ödeme yap|sipariş|siparişi|havale",
            "sil|kaldır|biçimlendir",
            "gönder|yayınla|paylaş|onayla|onaylıyorum|kabul et|kabul ediyorum|yanıtla|ilet|davet et|karşıya yükle",
        ],
    ),
    (
        "uk",
        [
            "купити|придбати|оплатити|сплатити|заплатити|замовити|оформити|переказати",
            "видалити|вилучити|стерти|форматувати|відкинути",
            "надіслати|відправити|опублікувати|підтвердити|прийняти|погоджуюсь|погоджуюся|відповісти|переслати|поділитися|запросити|вивантажити",
        ],
    ),
    (
        "vi",
        [
            "mua|thanh toán|đặt hàng|chuyển khoản|chuyển tiền",
            "xóa|xoá|loại bỏ|gỡ cài đặt|gỡ bỏ|định dạng",
            "gửi|đăng|xuất bản|xác nhận|chấp nhận|đồng ý|nộp|trả lời|chuyển tiếp|chia sẻ|tải lên|mời",
        ],
    ),
];

/// Languages without spaces between words, and Korean, whose endings are
/// written onto them: matched anywhere in the text.
pub(crate) const UNSPACED: &[(&str, Words)] = &[
    (
        "ja",
        [
            "購入|買う|支払|注文|決済|精算|振込|振り込|送金",
            "削除|消去|破棄|アンインストール|初期化|フォーマット",
            "送信|投稿|公開|確認|確定|提出|承諾|承認|同意|申し込|申込|返信|転送|共有|アップロード|招待",
        ],
    ),
    (
        "ko",
        [
            "구매|구입|결제|지불|주문|송금|이체",
            "삭제|제거|지우기|초기화|포맷",
            "보내기|전송|게시|발행|확인|제출|수락|동의|답장|회신|전달|공유|업로드|초대",
        ],
    ),
    (
        "th",
        [
            "ซื้อ|ชำระ|จ่าย|โอนเงิน",
            "ลบ|นำออก|ถอนการติดตั้ง|ฟอร์แมต|ละทิ้ง",
            "ส่ง|โพสต์|เผยแพร่|ยืนยัน|ยอมรับ|เห็นด้วย|ตอบกลับ|แชร์|แบ่งปัน|อัปโหลด|เชิญ",
        ],
    ),
    (
        "zh",
        [
            "购买|購買|支付|付款|下单|下單|订购|訂購|转账|轉帳|轉賬|汇款|匯款|结账|结帐|結帳",
            "删除|刪除|移除|卸载|解除安裝|擦除|抹掉|清除|清空|格式化|舍弃|捨棄",
            "发送|發送|傳送|寄出|发布|發布|發佈|发表|發表|提交|送出|确认|確認|接受|同意|回复|回覆|答复|转发|轉發|轉寄|分享|共享|共用|上传|上傳|邀请|邀請",
        ],
    ),
];

/// Words that are English ones too ("Midnight Commander", "First
/// responder"): they count only as the text's first word.
pub(crate) const FIRST: Words = [
    "commander",
    "remover|retirer|wis",
    "responder|accepter|inviter|submeter",
];
/// And one English forms start with ("Payer name"): it counts only when it
/// is all the text says, amounts and signs aside ("Payer 20,00 €").
pub(crate) const ALONE: Words = ["payer", "", ""];
