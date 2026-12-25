//! Changes to stored files, except deleting old ones by date and size.

use axum::extract::Path;
use axum::extract::rejection::PathRejection;
use axum::response::Response;
use tracing::info;

use super::super::login;
use super::super::media::invalid_file;
use super::super::page::PageContext;
use super::{
    Done, Failure, Submitted, Values, ask, checked, invalid, perform, section_info, show, values,
};
use crate::auth::sessions::Login;
use crate::tuwunel::Client;
use crate::tuwunel::id::MediaId;
use crate::view::actions::{Field, Form};
use crate::view::format::moment;
use crate::view::{Section, link};

fn media_back() -> (String, String) {
    ("/media".to_owned(), "Media".to_owned())
}

fn purge_cache_form(server: &str) -> Form {
    Form {
        heading: "Purge copies of files of other servers".to_owned(),
        address: "/media/purge-cache".to_owned(),
        effects: vec![
            "Copies stored before the chosen day are removed. They can be fetched again as long \
             as the other server still has them."
                .to_owned(),
            "They cannot be counted beforehand, as the server has no list of them.".to_owned(),
        ],
        fields: vec![Field::date("before", "Stored before (UTC), not in the future").required()],
        typed: Some(server.to_owned()),
        button: "Purge copies",
        ..Form::default()
    }
}

/// The form for purging copies of files of other servers.
pub(in crate::web) async fn purge_cache(context: PageContext) -> Response {
    let Some(login) = context.login() else {
        return login::required(&context);
    };
    let form = purge_cache_form(login.server());
    show(
        &context,
        &section_info("Purge remote media", Section::Media),
        ("/media", "Media"),
        form,
    )
}

/// Purges copies of files of other servers.
pub(in crate::web) async fn submit_purge_cache(context: PageContext, form: Submitted) -> Response {
    let checked = checked(&context, form, |values, login| {
        values.confirmed(login.server())?;
        values.deletion_date("before")
    });
    let (values, before) = match checked {
        Ok(checked) => checked,
        Err(response) => return *response,
    };
    let what = format!(
        "Purge remote media: stored before {}",
        moment(&Some(before), "")
    );
    let info = section_info("Purge remote media", Section::Media);
    perform(
        context,
        &info,
        what,
        media_back(),
        values.get("ticket"),
        |app, login| async move {
            let count = app.client.purge_media_cache(login.token(), before).await?;
            Ok(Done {
                remark: format!("{count} files were removed."),
                ..Done::default()
            })
        },
    )
}

/// A file from an address such as `mxc://server/id`, if it is one of this
/// server, which are the only ones that can be deleted one by one.
pub(super) fn own_file(address: &str, own_server: &str) -> Option<MediaId> {
    let (server, id) = address.strip_prefix("mxc://")?.split_once('/')?;
    MediaId::new(server, id).filter(|file| file.server.as_str() == own_server)
}

/// The files that the fields of a form name, each once.
fn chosen_files(values: &Values, own_server: &str) -> Result<Vec<MediaId>, String> {
    let mut addresses: Vec<_> = values.all("file").map(link::decoded).collect();
    addresses.sort_unstable();
    addresses.dedup();
    if addresses.is_empty() {
        return Err("Choose one or more files in a list of files.".to_owned());
    }
    let files = addresses
        .into_iter()
        .map(|address| own_file(&address?, own_server));
    let files: Option<Vec<_>> = files.collect();
    files.ok_or_else(|| "Only files of this server can be deleted one by one.".to_owned())
}

/// Deletes these files of this server, one after another.
pub(super) async fn delete_each(
    client: &Client,
    login: &Login,
    files: &[MediaId],
) -> Result<Done, Failure> {
    let (mut deleted, mut gone) = (0, 0);
    for (number, file) in files.iter().enumerate() {
        match client.delete_media(login.token(), file).await {
            Ok(()) => deleted += 1,
            // Lists and events can name files that were deleted before.
            Err(error) if error.has_code("M_NOT_FOUND") => gone += 1,
            Err(error) => {
                let left = files.len() - number - 1;
                let remark = format!(
                    "Stopped at {file}. {deleted} files were deleted before it, {left} after it \
                     were not tried."
                );
                return Err(Failure::Partly(error, remark));
            }
        }
    }
    let mut remark = format!("{deleted} files were deleted.");
    if gone > 0 {
        remark += &format!(" {gone} were already gone.");
    }
    Ok(Done {
        remark,
        ..Done::default()
    })
}

/// The form for deleting the files chosen in a list. It is a POST, as the
/// addresses of many files are too much for an address; it changes nothing.
pub(in crate::web) async fn choose_files(context: PageContext, chosen: Submitted) -> Response {
    let Some(login) = context.login() else {
        return login::required(&context);
    };
    let files = values(chosen).and_then(|values| chosen_files(&values, login.server()));
    let files = match files {
        Ok(files) => files,
        Err(text) => return invalid(&context, text),
    };
    let form = Form {
        heading: "Delete selected files".to_owned(),
        address: "/media/selected".to_owned(),
        effects: vec![
            format!(
                "Are you sure? The {} files listed below are deleted for good.",
                files.len()
            ),
            "A file that is used in rooms or profiles is gone there too.".to_owned(),
        ],
        items: files.iter().map(MediaId::to_string).collect(),
        fields: files
            .iter()
            .map(|file| Field::hidden("file", link::encoded(&file.to_string())))
            .collect(),
        typed: Some(login.server().to_owned()),
        button: "Delete files",
        ..Form::default()
    };
    show(
        &context,
        &section_info("Delete selected files", Section::Media),
        ("/media", "Media"),
        form,
    )
}

/// Deletes the chosen files.
pub(in crate::web) async fn submit_files(context: PageContext, form: Submitted) -> Response {
    let checked = checked(&context, form, |values, login| {
        values.confirmed(login.server())?;
        chosen_files(values, login.server())
    });
    let (values, files) = match checked {
        Ok(checked) => checked,
        Err(response) => return *response,
    };
    let what = format!("Delete {} selected files", files.len());
    let info = section_info("Delete selected files", Section::Media);
    perform(
        context,
        &info,
        what,
        media_back(),
        values.get("ticket"),
        |app, login| async move {
            // The count alone would not tell afterwards which files are gone.
            for file in &files {
                info!(user_id = login.user_id(), %file, "chosen for deletion");
            }
            delete_each(&app.client, &login, &files).await
        },
    )
}

/// Checks the address of a file that is to be deleted.
fn local_file(
    context: &PageContext,
    path: Result<Path<(String, String)>, PathRejection>,
) -> Result<MediaId, Box<Response>> {
    let Some(login) = context.login() else {
        return Err(Box::new(login::required(context)));
    };
    let file = path
        .ok()
        .and_then(|Path((server, id))| MediaId::new(&server, &id));
    let Some(file) = file else {
        return Err(Box::new(invalid_file().into_page(context)));
    };
    if file.server.as_str() != login.server() {
        let text = "Only files of this server can be deleted one by one.".to_owned();
        return Err(Box::new(invalid(context, text)));
    }
    Ok(file)
}

fn file_page(file: &MediaId) -> (String, String) {
    let address = link::media(file.server.as_str(), file.id());
    (address, format!("File {file}"))
}

/// The form for deleting one file.
pub(in crate::web) async fn delete_file(
    context: PageContext,
    path: Result<Path<(String, String)>, PathRejection>,
) -> Response {
    let file = match local_file(&context, path) {
        Ok(file) => file,
        Err(response) => return *response,
    };
    let back = file_page(&file);
    let activity = format!("Loading details of {file}");
    let info = section_info("Delete file", Section::Media);
    ask(context, &info, back, &activity, |app, login| async move {
        let details = app.client.media(login.token(), &file).await?.value;
        let mut effects = vec!["The file is removed from the server.".to_owned()];
        if let Some(name) = &details.upload_name {
            effects.push(format!("Name: {name}"));
        }
        if let Some(user) = &details.user_id {
            effects.push(format!("Uploaded by: {user}"));
        }
        let address = link::media(file.server.as_str(), file.id());
        Ok(vec![Form {
            heading: format!("Delete file: {file}"),
            address: format!("{address}/delete"),
            effects,
            typed: Some(file.to_string()),
            button: "Delete file",
            ..Form::default()
        }])
    })
}

/// Deletes one file.
pub(in crate::web) async fn submit_delete_file(
    context: PageContext,
    path: Result<Path<(String, String)>, PathRejection>,
    form: Submitted,
) -> Response {
    let file = match local_file(&context, path) {
        Ok(file) => file,
        Err(response) => return *response,
    };
    let confirmed = |values: &Values, _: &Login| values.confirmed(&file.to_string());
    let (values, ()) = match checked(&context, form, confirmed) {
        Ok(checked) => checked,
        Err(response) => return *response,
    };
    let what = format!("Delete file {file}");
    let info = section_info("Delete file", Section::Media);
    perform(
        context,
        &info,
        what,
        media_back(),
        values.get("ticket"),
        |app, login| async move {
            app.client.delete_media(login.token(), &file).await?;
            Ok(Done::default())
        },
    )
}
