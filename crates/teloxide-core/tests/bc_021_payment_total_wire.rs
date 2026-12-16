use teloxide_core::types::{
    Invoice, MessageKind, PreCheckoutQuery, RefundedPayment, SuccessfulPayment, Update, UpdateKind,
};

// Synthetic representation-limit probes, not assertions about currency/provider
// limits.
const LIMIT: u64 = (1 << 53) - 1;
const INVOICE: &str = r#"{"title":"t","description":"d","start_parameter":"start","currency":"RUB","total_amount":TOTAL}"#;
const PRE: &str = r#"{"id":"q","from":{"id":7,"is_bot":false,"first_name":"Ann"},"currency":"RUB","total_amount":TOTAL,"invoice_payload":"p"}"#;
const SUCCESS: &str = r#"{"currency":"RUB","total_amount":TOTAL,"invoice_payload":"p","telegram_payment_charge_id":"tg","provider_payment_charge_id":"prov"}"#;
const REFUND: &str = r#"{"currency":"XTR","total_amount":TOTAL,"invoice_payload":"p","telegram_payment_charge_id":"tg"}"#;

macro_rules! check_total {
    ($name:ident, $ty:ident, $json:ident, $ron:literal) => {
        #[test]
        fn $name() {
            for amount in [0, 145, u64::from(u32::MAX), u64::from(u32::MAX) + 1, LIMIT] {
                let digits = amount.to_string();
                let json = $json.replace("TOTAL", &digits);
                let ron = $ron.replace("TOTAL", &digits);
                let parsed: $ty =
                    serde_json::from_str(&json).unwrap_or_else(|e| panic!("{json}: {e}"));
                assert_eq!(parsed.total_amount, amount);
                let value = serde_json::to_value(&parsed).unwrap();
                assert_eq!(value["total_amount"].as_u64(), Some(amount));
                assert_eq!(serde_json::from_value::<$ty>(value).unwrap(), parsed);
                assert_eq!(ron::from_str::<$ty>(&ron).unwrap(), parsed);
                assert_eq!(
                    ron::from_str::<$ty>(&ron::to_string(&parsed).unwrap()).unwrap(),
                    parsed
                );
            }
            let mut wide: $ty = serde_json::from_str(&$json.replace("TOTAL", "145")).unwrap();
            let legacy: u32 = 145;
            wide.total_amount = u64::from(legacy);
            assert_eq!(u32::try_from(wide.total_amount).unwrap(), legacy);
            wide.total_amount = LIMIT + 1;
            assert!(u32::try_from(wide.total_amount).is_err());
            assert!(serde_json::to_string(&wide).unwrap_err().to_string().contains("int53"));
            assert!(ron::to_string(&wide).unwrap_err().to_string().contains("int53"));
            for bad in ["-1", "9007199254740992", "18446744073709551616", "1.5", "\"145\""] {
                assert!(
                    serde_json::from_str::<$ty>(&$json.replace("TOTAL", bad)).is_err(),
                    "{bad}"
                );
                assert!(ron::from_str::<$ty>(&$ron.replace("TOTAL", bad)).is_err(), "{bad}");
            }
        }
    };
}

check_total!(
    invoice,
    Invoice,
    INVOICE,
    r#"(title:"t",description:"d",start_parameter:"start",currency:"RUB",total_amount:TOTAL)"#
);
check_total!(
    pre_checkout,
    PreCheckoutQuery,
    PRE,
    r#"(id:"q",from:(id:7,is_bot:false,first_name:"Ann"),currency:"RUB",total_amount:TOTAL,invoice_payload:"p")"#
);
check_total!(
    successful,
    SuccessfulPayment,
    SUCCESS,
    r#"(currency:"RUB",total_amount:TOTAL,invoice_payload:"p",telegram_payment_charge_id:"tg",provider_payment_charge_id:"prov")"#
);
check_total!(
    refunded,
    RefundedPayment,
    REFUND,
    r#"(currency:"XTR",total_amount:TOTAL,invoice_payload:"p",telegram_payment_charge_id:"tg")"#
);

#[test]
fn nested_updates_keep_typed_amounts_above_u32() {
    let a = u64::from(u32::MAX) + 1;
    for (name, inner) in [
        ("pre_checkout_query", PRE),
        ("invoice", INVOICE),
        ("successful_payment", SUCCESS),
        ("refunded_payment", REFUND),
    ] {
        let inner = inner.replace("TOTAL", &a.to_string());
        let fixture = if name == "pre_checkout_query" {
            format!(r#"{{"update_id":42,"{name}":{inner}}}"#)
        } else {
            format!(
                r#"{{"update_id":42,"message":{{"message_id":1,"date":42,"chat":{{"id":7,"type":"private"}},"{name}":{inner}}}}}"#
            )
        };
        let update: Update = serde_json::from_str(&fixture).unwrap();
        let actual = match update.kind {
            UpdateKind::PreCheckoutQuery(q) => q.total_amount,
            UpdateKind::Message(m) => match m.kind {
                MessageKind::Invoice(m) => m.invoice.total_amount,
                MessageKind::SuccessfulPayment(m) => m.successful_payment.total_amount,
                MessageKind::RefundedPayment(m) => m.refunded_payment.total_amount,
                other => panic!("expected typed MessageKind for {name}: {other:?}"),
            },
            other => panic!("expected typed UpdateKind for {name}: {other:?}"),
        };
        assert_eq!(actual, a, "{name}");
    }
}
