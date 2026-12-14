use teloxide_core::types::{LabeledPrice, OrderInfo, PreCheckoutQuery, SuccessfulPayment};

#[test]
fn signed_components_and_optional_order_details_round_trip() {
    for amount in [-500, 0, 145, i64::from(u32::MAX)] {
        let price = LabeledPrice::new("component", amount);
        let wire = ron::to_string(&price).unwrap();
        assert_eq!(ron::from_str::<LabeledPrice>(&wire).unwrap(), price);
    }

    let base_pre = r#"id:"test",from:(id:7,is_bot:false,first_name:"Ann"),currency:"USD",total_amount:145,invoice_payload:"payload""#;
    let base_payment = r#"currency:"USD",total_amount:145,invoice_payload:"payload",telegram_payment_charge_id:"telegram",provider_payment_charge_id:"provider""#;
    for (field, expected) in [
        ("", None),
        (",order_info:Some(())", Some(OrderInfo::default())),
        (
            r#",order_info:Some((name:Some("Ann")))"#,
            Some(OrderInfo { name: Some("Ann".into()), ..OrderInfo::default() }),
        ),
    ] {
        let p: SuccessfulPayment = ron::from_str(&format!("({base_payment}{field})")).unwrap();
        let q: PreCheckoutQuery = ron::from_str(&format!("({base_pre}{field})")).unwrap();
        assert_eq!(p.order_info, expected);
        assert_eq!(q.order_info, expected);
        let p_ron = ron::to_string(&p).unwrap();
        let q_ron = ron::to_string(&q).unwrap();
        assert_eq!(ron::from_str::<SuccessfulPayment>(&p_ron).unwrap(), p);
        assert_eq!(ron::from_str::<PreCheckoutQuery>(&q_ron).unwrap(), q);
    }
}

#[test]
fn legacy_ron_order_field_has_an_explicit_migration() {
    let old = r#"(currency:"USD",total_amount:145,invoice_payload:"payload",order_info:(),telegram_payment_charge_id:"telegram",provider_payment_charge_id:"provider")"#;
    assert!(ron::from_str::<SuccessfulPayment>(old).is_err());
    let migrated = old.replace("order_info:()", "order_info:Some(())");
    let payment: SuccessfulPayment = ron::from_str(&migrated).unwrap();
    assert_eq!(payment.order_info, Some(OrderInfo::default()));
}
