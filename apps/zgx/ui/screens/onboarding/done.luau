local ds = require("@ds")
local actions = require("./actions")
export type Props = { on_back: () -> () }
return function(props: Props): Node
 return ds.Onboarding.Step {
  back = ds.Onboarding.Back { on_click = props.on_back },
  continue = { label = ui.t("onboarding.done.open_zeron") :: any, on_click = actions.finish },
  ds.Onboarding.Form {
   wide = true,
   title = ui.t("onboarding.done.title") :: any,
   body = ui.t("onboarding.done.body") :: any,
   ds.Settings.Group {
    ds.Settings.Row {
     label = ui.t("onboarding.done.local.label"),
     description = ui.t("onboarding.done.local.description"),
    },
   },
  },
 }
end
