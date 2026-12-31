use super::*;

#[test]
fn recursive_cuts_wait_for_a_later_split_parent() {
    recursive_exchange(Wake::Edit, "q:3=old", "k:1<q#1 n:2<q#2", "q:4=new");
}

#[test]
fn recursive_cuts_wait_for_later_merge_parents() {
    recursive_exchange(Wake::Edit, "a:3=a b:4=b", "k:1<a+b", "a:5=c b:6=d");
}

#[test]
fn recursive_cuts_wait_for_a_supplier_woken_by_an_earlier_raise() {
    recursive_exchange(Wake::Raise, "q:3=old", "k:1<q#1 n:2<q#2", "q:4=new");
    recursive_exchange(Wake::Raise, "a:3=a b:4=b", "k:1<a+b", "a:5=c b:6=d");
}

#[test]
fn recursive_cuts_wait_for_a_supplier_woken_by_a_settling_name() {
    recursive_exchange(Wake::Name, "q:3=old", "k:1<q#1 n:2<q#2", "q:4=new");
    recursive_exchange(Wake::Name, "a:3=a b:4=b", "k:1<a+b", "a:5=c b:6=d");
}

#[test]
fn a_parent_released_after_the_pool_closed_refuses_the_transfer() {
    recursive_exchange(Wake::Omission, "q:3=old", "k:1<q#1 n:2<q#2", "q:4=new");
    recursive_exchange(Wake::Omission, "a:3=a b:4=b", "k:1<a+b", "a:5=c b:6=d");
}

#[test]
fn recursive_cuts_keep_a_siblings_holders_when_no_parent_leaves() {
    for wake in [Wake::Edit, Wake::Raise, Wake::Name, Wake::Omission] {
        recursive_exchange(wake, "q:3=old", "k:1<q#1 n:2<q#2", "");
        recursive_exchange(wake, "a:3=a b:4=b", "k:1<a+b", "");
    }
}
