from client import (ActionAdapter, MediaAdapter, RequestAdapter, get_owners, media_file,
                    post_flags, post_flags_input, Problem, Upload, Download)


def use(request: RequestAdapter, send: ActionAdapter, media: MediaAdapter) -> None:
    page = get_owners(request)
    if page.ok:
        for row in page.page:
            owner: str | None = row.fields.owner
            print(row.id, owner, page.etag.upper())
    elif page.kind == "problem":
        problem: Problem = page.problem
        print(problem.code)
    else:
        print(page.kind)
    result = post_flags(send, post_flags_input(enabled=True, revision=1))
    if result.ok:
        if result.outcome == "Executed":
            print(result.value.revision + 1)
        else:
            print(result.route.upper(), result.committed)
    elif result.kind == "problem":
        print(result.problem.code)
    ticket = media_file.create(media)
    if ticket.ok:
        upload: Upload = ticket.value
        print(upload.offset + 1)
    read = media_file.download(media)
    if read.ok:
        download: Download = read.value
        print(len(download.data))
