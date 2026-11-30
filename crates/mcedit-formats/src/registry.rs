use crate::anvil::common::{VERSION_ANVIL, resolve_world_dir};
use crate::anvil::post113::{AnvilPost113Format, MIN_POST113_DATA_VERSION};
use crate::anvil::pre113::AnvilPre113Format;
use crate::schematic::classic::McSchematicFormat;
use mcedit_core::{
    BlockRegistry, FormatError, FormatResult, SchematicFormat, SchematicVolume, WorldFormat,
};
use mcedit_nbt::Endianness;
use std::path::Path;

pub struct FormatRegistry;

impl FormatRegistry {
    pub fn open_world(
        path: impl AsRef<Path>,
        registry: &BlockRegistry,
    ) -> FormatResult<Box<dyn WorldFormat>> {
        let root = resolve_world_dir(path.as_ref())?;
        let level_dat = root.join("level.dat");
        if !level_dat.exists() || root.join("chunks.dat").exists() || root.join("db").is_dir() {
            return Err(FormatError::UnsupportedFormat(root.display().to_string()));
        }
        let (_, root_nbt) = mcedit_nbt::read_nbt_file(&level_dat, Endianness::Big)?;
        let data = root_nbt
            .get_compound("Data")
            .ok_or_else(|| FormatError::Corrupt("level.dat missing Data compound".to_string()))?;
        let version = data.get_int("version").unwrap_or(VERSION_ANVIL);
        if version != VERSION_ANVIL {
            return Err(FormatError::UnsupportedVersion(format!(
                "expected Anvil version {VERSION_ANVIL}, found {version}"
            )));
        }
        let data_version = data
            .get_compound("Version")
            .and_then(|v| v.get_int("Id"))
            .or_else(|| data.get_int("DataVersion"))
            .unwrap_or(0);
        if data_version > MIN_POST113_DATA_VERSION {
            Ok(Box::new(AnvilPost113Format::from_root_and_version(
                root,
                data_version,
            )))
        } else {
            Ok(Box::new(AnvilPre113Format::from_root(root, registry)))
        }
    }

    pub fn open_schematic(
        path: impl AsRef<Path>,
        registry: &mut BlockRegistry,
    ) -> FormatResult<SchematicVolume> {
        let p = path.as_ref();
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if ext == "schematic" || ext.is_empty() {
            return McSchematicFormat.load(p, registry);
        }
        Err(FormatError::UnsupportedFormat(p.display().to_string()))
    }

    pub fn save_schematic(
        path: impl AsRef<Path>,
        volume: &SchematicVolume,
        registry: &BlockRegistry,
    ) -> FormatResult<()> {
        McSchematicFormat.save(path.as_ref(), volume, registry)
    }
}
