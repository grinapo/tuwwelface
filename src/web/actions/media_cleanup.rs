//! Deleting old files of this server, by date and size.
//!
//! The homeserver selects and deletes the files itself and cannot tell
//! beforehand which. So they are counted here first, from the lists of the
//! files that users uploaded, and the count is shown for confirmation. As the
//! day cannot be in the future, no files join the selection afterwards.

use axum::response::Response;
use tracing::warn;

use super::super::login;
use super::super::page::PageContext;
use super::{Done, Failure, Submitted, Values, ask, checked, invalid, perform, section_info};
use super::{show, values};
use crate::auth::sessions::Login;
use crate::tuwunel::id::UserId;
use crate::tuwunel::server_actions::CleanUp;
use crate::tuwunel::user::MediaQuery;
use crate::tuwunel::{Client, NO_LIMIT};
use crate::view::Section;
use crate::view::actions::{Field, Form};
use crate::view::format::{moment, size};

const TITLE: &str = "Delete old files";

/// How many files there are, and their size.
#[derive(Default)]
struct Count {
    files: u64,
    bytes: u64,
}

fn request_form(server: &str) -> Form {
    Form {
        heading: "Delete old files of this server".to_owned(),
        address: "/media/cleanup/count".to_owned(),
        effects: vec![format!(
            "All files of {server} that are older than the chosen day, and larger than the \
             chosen size, are deleted. They are counted first; nothing is deleted before you \
             confirm."
        )],
        fields: vec![
            Field::date("before", "Stored before (UTC), not in the future").required(),
            Field::number("larger_than", "Larger than, in bytes", "0"),
            Field::check("keep_profiles", "Keep pictures of profiles", true),
        ],
        button: "Count files",
        ..Form::default()
    }
}

/// The files that the fields of a form ask to delete.
fn selection(values: &Values) -> Result<CleanUp, String> {
    Ok(CleanUp {
        before: values.deletion_date("before")?,
        larger_than: values.number("larger_than")?.unwrap_or(0),
        keep_profiles: values.is_checked("keep_profiles"),
    })
}

/// Counts the uploaded files that are older and larger than asked for.
async fn count(client: &Client, login: &Login, files: &CleanUp) -> Result<Count, Failure> {
    let token = login.token();
    let users = client.media_use_before(token, files.before).await;
    let users = users.map_err(Failure::Unchanged)?.value;
    let mut count = Count::default();
    for user in users {
        // Without a limit of the size, the statistics say all that is needed.
        if files.larger_than == 0 {
            count.files += user.media_count;
            count.bytes += user.media_length;
            continue;
        }
        let Some(id) = UserId::parse(&user.user_id).filter(|id| id.server() == login.server())
        else {
            warn!(
                uploader = user.user_id,
                "files of this uploader not counted"
            );
            continue;
        };
        let all = MediaQuery {
            sort: None,
            from: 0,
            limit: NO_LIMIT,
        };
        let media = client.user_media(token, &id, all).await;
        for file in media.map_err(Failure::Unchanged)?.value.media {
            let length = file.media_length.unwrap_or(0);
            let is_old = file.created_ts.is_some_and(|time| time < files.before);
            if is_old && length > files.larger_than {
                count.files += 1;
                count.bytes += length;
            }
        }
    }
    Ok(count)
}

/// The form that shows the count and asks for confirmation.
fn confirmation(server: &str, date: &str, files: &CleanUp, count: &Count) -> Form {
    let mut effects = vec![format!(
        "Are you sure? {} files with {} in total, stored before {date} and larger than {} \
         bytes, are deleted for good.",
        count.files,
        size(&count.bytes),
        files.larger_than
    )];
    effects.push(
        "Only files that users uploaded are counted. Files without a known uploader that match \
         are deleted as well."
            .to_owned(),
    );
    if files.keep_profiles {
        effects.push(
            "Pictures of profiles and rooms are counted, but kept, so fewer files may be deleted."
                .to_owned(),
        );
    }
    let mut fields = vec![
        Field::hidden("before", date),
        Field::hidden("larger_than", files.larger_than.to_string()),
    ];
    if files.keep_profiles {
        fields.push(Field::hidden("keep_profiles", "yes"));
    }
    Form {
        heading: "Delete old files of this server".to_owned(),
        address: "/media/cleanup".to_owned(),
        effects,
        fields,
        typed: Some(server.to_owned()),
        button: "Delete files",
        ..Form::default()
    }
}

/// The form that asks which files to delete.
pub(in crate::web) async fn clean_up(context: PageContext) -> Response {
    let Some(login) = context.login() else {
        return login::required(&context);
    };
    let form = request_form(login.server());
    show(
        &context,
        &section_info(TITLE, Section::Media),
        ("/media", "Media"),
        form,
    )
}

/// Counts the files and shows the form to confirm. Nothing is changed.
pub(in crate::web) async fn count_files(context: PageContext, form: Submitted) -> Response {
    if context.login().is_none() {
        return login::required(&context);
    }
    let parsed = values(form).and_then(|values| {
        let files = selection(&values)?;
        Ok((files, values.get("before").trim().to_owned()))
    });
    let (files, date) = match parsed {
        Ok(parsed) => parsed,
        Err(text) => return invalid(&context, text),
    };
    let info = section_info(TITLE, Section::Media);
    let back = ("/media".to_owned(), "Media".to_owned());
    ask(
        context,
        &info,
        back,
        "Counting old files",
        |app, login| async move {
            let count = count(&app.client, &login, &files).await?;
            Ok(vec![confirmation(login.server(), &date, &files, &count)])
        },
    )
}

/// Deletes old files.
pub(in crate::web) async fn submit_clean_up(context: PageContext, form: Submitted) -> Response {
    let checked = checked(&context, form, |values, login| {
        values.confirmed(login.server())?;
        selection(values)
    });
    let (values, files) = match checked {
        Ok(checked) => checked,
        Err(response) => return *response,
    };
    let profiles = if files.keep_profiles {
        ", pictures of profiles kept"
    } else {
        ""
    };
    let what = format!(
        "{TITLE}: stored before {}, larger than {} bytes{profiles}",
        moment(&Some(files.before), ""),
        files.larger_than
    );
    let info = section_info(TITLE, Section::Media);
    let back = ("/media".to_owned(), "Media".to_owned());
    perform(
        context,
        &info,
        what,
        back,
        values.get("ticket"),
        |app, login| async move {
            let count = app.client.clean_up_media(login.token(), &files).await?;
            Ok(Done {
                remark: format!("{count} files were deleted."),
                ..Done::default()
            })
        },
    )
}
