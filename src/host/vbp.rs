use std::path::{Path, PathBuf};

use crate::host::project::{
    ProjectComponent, ProjectDefinition, ProjectFile, ProjectFileKind, ProjectReference,
    ProjectResource, ProjectStartup,
};
use crate::host::{HostError, HostResult};

pub fn parse_vbp_project(text: &str, root_dir: &Path) -> HostResult<ProjectDefinition> {
    let mut startup = ProjectStartup::SubMain("Main".to_string());
    let mut files = Vec::new();
    let mut references = Vec::new();
    let mut components = Vec::new();
    let mut resources = Vec::new();
    let mut settings = Vec::new();

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('\'') {
            continue;
        }

        if let Some(value) = trimmed.strip_prefix("Startup=") {
            startup = normalize_startup(value);
            continue;
        }

        match parse_project_entry(trimmed, root_dir)? {
            Some(ProjectEntry::File(file)) => files.push(file),
            Some(ProjectEntry::Reference(reference)) => references.push(reference),
            Some(ProjectEntry::Component(component)) => components.push(component),
            Some(ProjectEntry::Resource(resource)) => resources.push(resource),
            Some(ProjectEntry::Setting(key, value)) => settings.push((key, value)),
            None => {}
        }
    }

    if files.is_empty() {
        return Err(HostError::new(
            "project does not reference any project files",
        ));
    }

    Ok(ProjectDefinition {
        root_dir: root_dir.to_path_buf(),
        startup,
        files,
        forms: Vec::new(),
        frx_files: Vec::new(),
        references,
        components,
        resources,
        settings,
    })
}

enum ProjectEntry {
    File(ProjectFile),
    Reference(ProjectReference),
    Component(ProjectComponent),
    Resource(ProjectResource),
    Setting(String, String),
}

fn parse_project_entry(line: &str, root_dir: &Path) -> HostResult<Option<ProjectEntry>> {
    if let Some(rest) = line.strip_prefix("Module=") {
        return Ok(Some(ProjectEntry::File(parse_named_file(
            rest,
            root_dir,
            ProjectFileKind::Module,
        )?)));
    }

    if let Some(rest) = line.strip_prefix("Class=") {
        return Ok(Some(ProjectEntry::File(parse_named_file(
            rest,
            root_dir,
            ProjectFileKind::Class,
        )?)));
    }

    if let Some(rest) = line.strip_prefix("Form=") {
        return Ok(Some(ProjectEntry::File(parse_form_file(rest, root_dir))));
    }

    if let Some(raw) = line.strip_prefix("Reference=") {
        return Ok(Some(ProjectEntry::Reference(parse_reference(
            raw.trim(),
            root_dir,
        ))));
    }

    if let Some(raw) = line.strip_prefix("Object=") {
        return Ok(Some(ProjectEntry::Component(parse_component(
            raw.trim(),
            root_dir,
        ))));
    }

    if let Some(path) = line.strip_prefix("ResFile32=") {
        return Ok(Some(ProjectEntry::Resource(ProjectResource {
            kind: "ResFile32".to_string(),
            path: normalize_project_path(root_dir, path.trim().trim_matches('"')),
        })));
    }

    if let Some(path) = line.strip_prefix("IconForm=") {
        return Ok(Some(ProjectEntry::Resource(ProjectResource {
            kind: "IconForm".to_string(),
            path: normalize_project_path(root_dir, path.trim().trim_matches('"')),
        })));
    }

    if let Some((key, value)) = line.split_once('=') {
        return Ok(Some(ProjectEntry::Setting(
            key.trim().to_string(),
            value.trim().to_string(),
        )));
    }

    Ok(Some(ProjectEntry::Setting(
        line.trim().to_string(),
        String::new(),
    )))
}

fn parse_reference(raw: &str, root_dir: &Path) -> ProjectReference {
    let parts = raw.split('#').collect::<Vec<_>>();
    let guid = parts.first().map(|part| part.trim().to_string());
    let version = if parts.len() >= 2 {
        Some(parts[1].trim().to_string())
    } else {
        None
    };
    let path = if parts.len() >= 4 {
        let text = parts[3].trim();
        (!text.is_empty()).then(|| normalize_project_path(root_dir, text))
    } else {
        None
    };
    let description = parts.last().map(|part| part.trim().to_string());
    ProjectReference {
        raw: raw.to_string(),
        guid,
        version,
        path,
        description,
    }
}

fn parse_component(raw: &str, root_dir: &Path) -> ProjectComponent {
    let mut guid = None;
    let mut version = None;
    let mut path = None;
    if let Some((left, right)) = raw.split_once(';') {
        path = Some(normalize_project_path(root_dir, right.trim()));
        let left_parts = left.split('#').collect::<Vec<_>>();
        guid = left_parts.first().map(|part| part.trim().to_string());
        if left_parts.len() >= 2 {
            version = Some(left_parts[1].trim().to_string());
        }
    }
    ProjectComponent {
        raw: raw.to_string(),
        guid,
        version,
        path,
    }
}

fn parse_named_file(
    value: &str,
    root_dir: &Path,
    kind: ProjectFileKind,
) -> HostResult<ProjectFile> {
    let Some((logical_name, relative_path)) = value.split_once(';') else {
        return Err(HostError::new(format!(
            "invalid project entry `{value}`: expected `Name; path`"
        )));
    };

    let logical_name = logical_name.trim().to_string();
    let relative_path = relative_path.trim();
    let path = normalize_project_path(root_dir, relative_path);

    Ok(ProjectFile {
        logical_name,
        path,
        kind,
    })
}

fn parse_form_file(value: &str, root_dir: &Path) -> ProjectFile {
    let relative_path = value.trim();
    let path = normalize_project_path(root_dir, relative_path);
    let logical_name = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("Form")
        .to_string();
    ProjectFile {
        logical_name,
        path,
        kind: ProjectFileKind::Form,
    }
}

fn normalize_project_path(root_dir: &Path, relative_path: &str) -> PathBuf {
    let path = PathBuf::from(relative_path.replace('\\', "/"));
    if path.is_absolute() {
        path
    } else {
        root_dir.join(path)
    }
}

fn normalize_startup(value: &str) -> ProjectStartup {
    let trimmed = value.trim().trim_matches('"');
    if trimmed.eq_ignore_ascii_case("sub main") {
        ProjectStartup::SubMain("Main".to_string())
    } else if let Some(stripped) = trimmed.strip_prefix("Sub ") {
        ProjectStartup::SubMain(
            stripped
                .rsplit('.')
                .next()
                .unwrap_or(stripped)
                .trim()
                .to_string(),
        )
    } else if trimmed.contains('.') {
        ProjectStartup::Other(trimmed.to_string())
    } else if let Some(last) = trimmed.rsplit('.').next() {
        ProjectStartup::Form(last.trim().to_string())
    } else {
        ProjectStartup::SubMain("Main".to_string())
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::host::project::{ProjectFileKind, ProjectStartup};
    use crate::host::vbp::parse_vbp_project;

    #[test]
    fn parses_module_and_class_entries() {
        let project = parse_vbp_project(
            "Type=Exe\nStartup=\"Sub Main\"\nModule=Main; main.bas\nClass=Counter; counter.cls\n",
            Path::new("C:\\project"),
        )
        .unwrap();

        assert_eq!(project.startup, ProjectStartup::SubMain("Main".to_string()));
        assert_eq!(project.files.len(), 2);
        assert_eq!(project.files[0].kind, ProjectFileKind::Module);
        assert_eq!(project.files[1].kind, ProjectFileKind::Class);
    }

    #[test]
    fn preserves_forms_references_resources_and_settings() {
        let project = parse_vbp_project(
            "Type=Exe\nStartup=\"MainForm\"\nModule=Main; main.bas\nForm=main.frm\nReference=*\\G{00020430-0000-0000-C000-000000000046}#2.0#0#..\\stdole2.tlb#OLE Automation\nObject={11111111-1111-1111-1111-111111111111}#1.0#0; mscomctl.ocx\nResFile32=\"app.res\"\nMajorVer=1\nMinorVer=2\n",
            Path::new("C:\\project"),
        )
        .unwrap();

        assert_eq!(
            project.startup,
            ProjectStartup::Form("MainForm".to_string())
        );
        assert_eq!(project.files.len(), 2);
        assert_eq!(project.files[1].kind, ProjectFileKind::Form);
        assert_eq!(project.references.len(), 1);
        assert_eq!(project.components.len(), 1);
        assert_eq!(project.resources.len(), 1);
        assert!(
            project
                .settings
                .iter()
                .any(|(key, value)| key == "MajorVer" && value == "1")
        );
    }
}
