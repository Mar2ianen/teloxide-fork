namespace chat_permissions_spec

def effective (pin send : Bool) (topics reactions editTag : Option Bool) :
    Bool × Bool × Bool :=
  (topics.getD pin, reactions.getD send, editTag.getD pin)

end chat_permissions_spec
