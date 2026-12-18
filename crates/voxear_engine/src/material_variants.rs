//! Material variants: a `.material` that names another as its `parent` and
//! writes only what it changes. Its values are its parent's, as that one's
//! are its own parent's, with its own written over them; `cleared` lists the
//! keys it puts back to their defaults where its parent set them, as a map
//! taken away. A custom shader's properties are kept one by one, as
//! `properties.<name>` when cleared. Changing a parent changes every variant
//! of it that does not set the same value itself.

use anyhow::{Context, Result, bail};
use voxear_assets::AssetGuid;

use crate::MaterialData;

/// How many parents up a variant may reach, its parent's parent and on.
pub const MOST_PARENTS: usize = 8;

const PARENT: &str = "parent";
const CLEARED: &str = "cleared";
const PROPERTIES: &str = "properties";

/// The parent a `.material` file's `text` names, if it is a variant.
pub fn parent_of(text: &str) -> Option<AssetGuid> {
    let table: toml::Table = toml::from_str(text).ok()?;
    table.get(PARENT)?.as_str()?.parse().ok()
}

/// A material's values from its file's `text`: a variant's own laid over
/// its parent's, and those over their parent's, as `parent_text` reads each
/// parent's file. A material with no parent is its own values as written.
pub fn resolve(text: &str, mut parent_text: impl FnMut(AssetGuid) -> Result<String>) -> Result<MaterialData> {
    let own: toml::Table = toml::from_str(text)?;
    let named = named_parent(&own)?;
    let mut chain = vec![own];
    let mut seen = Vec::new();
    while let Some(parent) = chain.last().map(named_parent).transpose()?.flatten() {
        if seen.contains(&parent) {
            bail!("material {parent} is a parent of itself, through its variants");
        }
        if seen.len() == MOST_PARENTS {
            bail!("a material's parents reach more than {MOST_PARENTS} deep");
        }
        seen.push(parent);
        let text = parent_text(parent).with_context(|| format!("reading parent material {parent}"))?;
        chain.push(toml::from_str(&text).with_context(|| format!("reading parent material {parent}"))?);
    }
    let mut merged = toml::Table::new();
    for table in chain.into_iter().rev() {
        lay_over(&mut merged, table);
    }
    if let Some(parent) = named {
        merged.insert(PARENT.into(), toml::Value::String(parent.to_string()));
    }
    Ok(merged.try_into()?)
}

/// The text a variant's file is written as: `data`'s parent, and only what
/// `data` sets otherwise than `parent`, its parent's values as they come to
/// once resolved.
pub fn variant_text(data: &MaterialData, parent: &MaterialData) -> Result<String> {
    let guid = data.parent.context("a variant names its parent")?;
    let own = toml::Table::try_from(MaterialData { cleared: Vec::new(), ..data.clone() })?;
    let theirs = toml::Table::try_from(MaterialData { parent: None, cleared: Vec::new(), ..parent.clone() })?;
    let mut written = toml::Table::new();
    written.insert(PARENT.into(), toml::Value::String(guid.to_string()));
    let mut cleared = Vec::new();
    for (key, value) in own.iter().filter(|(key, _)| *key != PARENT && *key != PROPERTIES) {
        if theirs.get(key) != Some(value) {
            written.insert(key.clone(), value.clone());
        }
    }
    cleared.extend(theirs.keys().filter(|key| *key != PROPERTIES && !own.contains_key(*key)).cloned());
    // A custom shader's properties one by one.
    let table = |values: &toml::Table| values.get(PROPERTIES).and_then(toml::Value::as_table).cloned();
    let (own_properties, their_properties) = (table(&own).unwrap_or_default(), table(&theirs).unwrap_or_default());
    let changed: toml::Table = own_properties
        .iter()
        .filter(|(name, value)| their_properties.get(*name) != Some(value))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    if !changed.is_empty() {
        written.insert(PROPERTIES.into(), toml::Value::Table(changed));
    }
    let gone = their_properties.keys().filter(|name| !own_properties.contains_key(*name));
    cleared.extend(gone.map(|name| format!("{PROPERTIES}.{name}")));
    if !cleared.is_empty() {
        written.insert(CLEARED.into(), toml::Value::Array(cleared.into_iter().map(toml::Value::String).collect()));
    }
    Ok(toml::to_string(&written)?)
}

/// The parent a material's values name, if any.
fn named_parent(table: &toml::Table) -> Result<Option<AssetGuid>> {
    let Some(value) = table.get(PARENT) else { return Ok(None) };
    let text = value.as_str().context("a material's parent is a GUID")?;
    Ok(Some(text.parse().map_err(|_| anyhow::anyhow!("{text} is not a material's GUID"))?))
}

/// Lays a variant's `own` values over `merged`, its parents' so far: what
/// it clears taken away first, then what it writes, a custom shader's
/// properties one by one.
fn lay_over(merged: &mut toml::Table, mut own: toml::Table) {
    let cleared = own.remove(CLEARED);
    for key in cleared.iter().flat_map(|list| list.as_array().into_iter().flatten()).filter_map(toml::Value::as_str) {
        match key.split_once('.') {
            Some((PROPERTIES, name)) => {
                if let Some(properties) = merged.get_mut(PROPERTIES).and_then(toml::Value::as_table_mut) {
                    properties.remove(name);
                }
            }
            _ => {
                merged.remove(key);
            }
        }
    }
    own.remove(PARENT);
    for (key, value) in own {
        let both = (merged.get_mut(&key).and_then(toml::Value::as_table_mut), value.as_table());
        match both {
            (Some(below), Some(above)) if key == PROPERTIES => below.extend(above.clone()),
            _ => {
                merged.insert(key, value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guid(n: u8) -> AssetGuid {
        format!("{:032x}", u128::from(n)).parse().unwrap()
    }

    #[test]
    fn a_variant_takes_its_parents_values_and_writes_only_its_own() {
        let stone = guid(1);
        let parent = "color = [0.5, 0.5, 0.5]\nroughness = 0.9\nfoliage = true\n";
        let text = format!("parent = \"{stone}\"\nroughness = 0.3\ncleared = [\"foliage\"]\n");
        let data = resolve(&text, |at| if at == stone { Ok(parent.into()) } else { bail!("no {at}") }).unwrap();
        // Its parent's colour, its own roughness, and foliage put back to its default.
        assert_eq!((data.color, data.roughness, data.foliage, data.parent), ([0.5; 3], 0.3, false, Some(stone)));
        // Written back, only what differs from the parent.
        let theirs: MaterialData = toml::from_str(parent).unwrap();
        let written = variant_text(&data, &theirs).unwrap();
        let keys: Vec<String> = toml::from_str::<toml::Table>(&written).unwrap().keys().cloned().collect();
        assert_eq!(keys, ["cleared", "parent", "roughness"], "{written}");
        assert_eq!(resolve(&written, |_| Ok(parent.into())).unwrap(), data, "and read back the same");
        // A parent's change shows in the variant where it does not set its own.
        let redder = "color = [0.9, 0.1, 0.1]\nroughness = 0.9\nfoliage = true\n";
        let data = resolve(&text, |_| Ok(redder.into())).unwrap();
        assert_eq!((data.color, data.roughness), ([0.9, 0.1, 0.1], 0.3));
    }

    #[test]
    fn parents_chain_up_and_never_round() {
        let (base, middle) = (guid(1), guid(2));
        let texts = |at: AssetGuid| -> Result<String> {
            match at {
                at if at == base => Ok("metallic = 1.0\nroughness = 0.5\n".into()),
                at if at == middle => Ok(format!("parent = \"{base}\"\nroughness = 0.2\n")),
                _ => bail!("no {at}"),
            }
        };
        let data = resolve(&format!("parent = \"{middle}\"\nglass = true\n"), texts).unwrap();
        assert_eq!((data.metallic, data.roughness, data.glass), (1.0, 0.2, true));
        // A loop is refused, as is a parent that cannot be read.
        let round = format!("parent = \"{base}\"\n");
        assert!(resolve(&round, |_| Ok(round.clone())).is_err());
        assert!(resolve(&format!("parent = \"{}\"\n", guid(9)), texts).is_err());
    }

    #[test]
    fn a_custom_shaders_properties_are_kept_one_by_one() {
        let base = guid(1);
        let parent =
            "shader = \"builtin:toon\"\n[properties]\nBands = 3.0\nOutline = true\nTint = [1.0, 0.0, 0.0, 1.0]\n";
        let theirs: MaterialData = toml::from_str(parent).unwrap();
        let mut data = MaterialData { parent: Some(base), ..theirs.clone() };
        data.properties.insert("Bands".into(), crate::content::PropertyValue::Number(5.0));
        data.properties.remove("Outline");
        let written = variant_text(&data, &theirs).unwrap();
        let table: toml::Table = toml::from_str(&written).unwrap();
        assert!(!table.contains_key("shader"), "the parent's shader, not written again");
        assert_eq!(table[PROPERTIES].as_table().unwrap().len(), 1, "only the property it changes: {written}");
        let read = resolve(&written, |_| Ok(parent.into())).unwrap();
        assert_eq!(read.properties.len(), 2);
        assert!(read.properties.contains_key("Tint") && !read.properties.contains_key("Outline"));
        assert_eq!(read.properties["Bands"], crate::content::PropertyValue::Number(5.0));
    }
}
