// Family 4: AdmittedQueryWindowPage inner field is private to worth-store-application.
use worth_store_application::AdmittedQueryWindowPage;

pub fn bypass_admitted_page_inner(page: AdmittedQueryWindowPage<()>) {
    let _inner = page.inner;
}

fn main() {}
