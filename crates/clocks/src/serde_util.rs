//! Internal serde helpers for Phase 0 `ecclesia-temporal` types.

pub(crate) mod instant {
    use ecclesia_temporal::AbsoluteInstant;
    use serde::{Deserialize, Deserializer, Serializer};

    pub(crate) fn serialize<S>(value: &AbsoluteInstant, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_i64(value.utc_ms())
    }

    pub(crate) fn deserialize<'de, D>(deserializer: D) -> Result<AbsoluteInstant, D::Error>
    where
        D: Deserializer<'de>,
    {
        let utc_ms = i64::deserialize(deserializer)?;
        Ok(AbsoluteInstant::from_utc_ms(utc_ms))
    }
}

pub(crate) mod opt_instant {
    use ecclesia_temporal::AbsoluteInstant;
    use serde::{Deserialize, Deserializer, Serializer};

    pub(crate) fn serialize<S>(
        value: &Option<AbsoluteInstant>,
        serializer: S,
    ) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match value {
            Some(instant) => serializer.serialize_some(&instant.utc_ms()),
            None => serializer.serialize_none(),
        }
    }

    pub(crate) fn deserialize<'de, D>(deserializer: D) -> Result<Option<AbsoluteInstant>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let utc_ms = Option::<i64>::deserialize(deserializer)?;
        Ok(utc_ms.map(AbsoluteInstant::from_utc_ms))
    }
}
